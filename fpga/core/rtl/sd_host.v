// SPDX-License-Identifier: GPL-3.0-or-later
// SD card host: one command, with up to 16 blocks to or from an 8 KiB buffer.
//
// The processor's registers, 32 bits, word addresses:
//   0 ID       "SDC1"
//   1 ARG
//   2 CMD      a write starts the command, unless one is running
//              [5:0] index      [7:6] response: 0 none, 1 48 bits, 2 136 bits
//              [8] data         [9] data goes to the card
//              [10] DAT0-3, else DAT0            [11] 80 clocks before it
//              [12] wait while the card holds DAT0 low after the response
//              [14:13] block: 0 512 bytes, 1 8, 2 64    [19:16] blocks less 1
//   3 STATUS   [0] running, then of the last command: [1] refused,
//              [2] no response, [3] response CRC, [4] no data from the card,
//              [5] data CRC or end bit, [6] the card rejected a block,
//              [7] the card stayed busy, [12:8] blocks done
//              live pins: [19:16] DAT, [20] CMD, [21] detect
//   4 RESP     a 48-bit response's argument
//   5-8        a 136-bit response, bits 127:96 first
//   9 CLOCK    [7:0] period, 2 or more clocks   [11:8] sample point: clocks
//              after the falling edge ending a bit, plus LATENCY
//   10 DATA    the buffer at PTR, which moves on; a word's low byte is first
//   11 PTR
//   12 TIMEOUT clocks to wait for a block, or for busy to end
//   13 KEY     "WRIT" permits CMD24, CMD25 and data to the card
// The buffer and PTR are the command's while it runs.
//
// CMD12, 0, 2 and the rest listed in `reads` cannot change a card's contents.
// Anything else but 24 and 25 is refused whatever KEY holds, and a refused
// command never reaches the pins. DAT is driven only for data to the card.
//
// The pins are registered once in `pad`, to be placed beside them.
`default_nettype none
module sd_host #(
    parameter [27:0] TIMEOUT = 28'd37_500_000,
    parameter [7:0]  PERIOD = 8'd188        // 399 kHz of 75 MHz
) (
    input  wire        clk,
    input  wire        rst,
    input  wire        strobe,      // one clock, with addr, write and wdata
    input  wire        write,
    input  wire [3:0]  addr,
    input  wire [31:0] wdata,
    output reg  [31:0] rdata,       // two clocks after strobe
    output wire        sd_clk,
    output wire        cmd_o,
    output wire        cmd_oe,
    input  wire        cmd_i,
    output wire [3:0]  dat_o,
    output wire        dat_oe,
    input  wire [3:0]  dat_i,
    input  wire        detect
);
    localparam [31:0] KEY = "WRIT";

    // ---- registers
    reg [31:0] arg, key;
    reg [19:0] cmd;
    reg [7:0]  period;
    reg [3:0]  sample;
    reg [27:0] timeout;
    reg [10:0] ptr;
    reg        start;
    wire [31:0] word;               // the buffer's output
    wire [5:0] index = cmd[5:0];
    wire       want48 = cmd[6], want136 = cmd[7], want_data = cmd[8], outward = cmd[9];
    wire       wide = cmd[10], lead = cmd[11], want_busy = cmd[12];
    wire       want_resp = want48 | want136;

    reg reads;
    always @* case (index)
        6'd0, 6'd2, 6'd3, 6'd6, 6'd7, 6'd8, 6'd9, 6'd10, 6'd12, 6'd13, 6'd16,
        6'd17, 6'd18, 6'd41, 6'd51, 6'd55: reads = 1'b1;
        default: reads = 1'b0;
    endcase
    wire writes = index == 6'd24 || index == 6'd25;
`ifdef MUTANT_KEY
    wire permitted = reads || writes;
`else
    wire permitted = (reads && !(want_data && outward)) || (writes && key == KEY);
`endif

    // ---- the clock, and when the card's bits are taken
    localparam [2:0] IDLE = 0, CHECK = 1, LEAD = 2, SEND = 3, WAIT = 4, TRAIL = 5;
    reg [2:0]  state;
    reg [7:0]  phase;
    reg        ck, cmd_q, cmd_drive, dat_drive;
    reg [3:0]  dat_q;
    wire       running = state != IDLE && state != CHECK;
    wire       fall = running && phase == 8'd0;
    // One entry a clock: a bit ended, and whose it was.
    reg [15:0] fell, cmd_ours, dat_ours;
    reg        take_cmd, take_dat;
    wire       cmd_in, detect_in;
    wire [3:0] dat_in;
    always @(posedge clk) begin
        if (rst || !running) begin
            ck <= 1'b0;
            phase <= period - 8'd1;
        end else begin
            phase <= fall ? period - 8'd1 : phase - 8'd1;
            if (fall) ck <= 1'b0;
            else if (phase == {1'b0, period[7:1]}) ck <= 1'b1;
        end
        fell <= rst ? 16'd0 : {fell[14:0], fall};
        cmd_ours <= {cmd_ours[14:0], cmd_drive};
        dat_ours <= {dat_ours[14:0], dat_drive};
        take_cmd <= fell[sample] && !cmd_ours[sample];
        take_dat <= fell[sample] && !dat_ours[sample];
    end
    sd_pads pad (
        .clk(clk), .ck(ck), .cmd(cmd_q), .cmd_drive(cmd_drive), .dat(dat_q), .dat_drive(dat_drive),
        .sd_clk(sd_clk), .cmd_o(cmd_o), .cmd_oe(cmd_oe), .dat_o(dat_o), .dat_oe(dat_oe),
        .cmd_i(cmd_i), .dat_i(dat_i), .detect(detect),
        .cmd_in(cmd_in), .dat_in(dat_in), .detect_in(detect_in));

    function automatic [6:0] crc7(input [6:0] c, input b);
        crc7 = {c[5:0], 1'b0} ^ ((c[6] ^ b) ? 7'h09 : 7'h00);
    endfunction
    function automatic [15:0] crc16(input [15:0] c, input b);
        crc16 = {c[14:0], 1'b0} ^ ((c[15] ^ b) ? 16'h1021 : 16'h0000);
    endfunction

    // ---- the command and its response
    reg [39:0]  out;
    reg [6:0]   out_crc;
    reg [7:0]   count;
    reg         resp_on, resp_done;
    reg [7:0]   resp_left;
    reg [135:0] resp;
    reg [6:0]   resp_crc;
    reg         e_refused, e_resp, e_resp_crc, e_none, e_crc, e_reject, e_busy;

    // ---- the data
    localparam [3:0] D_DONE = 0, D_START = 1, D_BITS = 2, D_CRC = 3,
        D_GAP = 4, D_OUT = 5, D_OUT_CRC = 6, D_END = 7, D_TOKEN = 8, D_VERDICT = 9, D_BUSY = 10,
        D_RESP = 11;
    reg [3:0]  d;
    reg [27:0] timer;
    reg        expired;
    reg [12:0] left;                // bits or nibbles of the block
    reg [4:0]  crc_left;
    reg [15:0] crc [0:3];
    reg [31:0] shift;
    reg [4:0]  bits;                // of the word, taken or sent
    reg [2:0]  gap;
    reg [4:0]  blocks;              // done
    reg [3:0]  token;
    reg        engine_write;
    reg [31:0] engine_data;
    reg        restart;             // a new block begins
    integer n;
    wire [12:0] length = cmd[14:13] == 2'd0 ? 13'd4096 : cmd[14:13] == 2'd1 ? 13'd64 : 13'd512;
    wire [12:0] steps = wide ? length >> 2 : length;
    wire [4:0]  step = wide ? 5'd4 : 5'd1;
    wire [31:0] shifted = wide ? {shift[27:0], dat_in} : {shift[30:0], dat_in[0]};
    wire        last_block = blocks[3:0] == cmd[19:16];
    wire [3:0]  crc_bad = {|crc[3], |crc[2], |crc[1], |crc[0]};
    function automatic [31:0] swap(input [31:0] w);
        swap = {w[7:0], w[15:8], w[23:16], w[31:24]};
    endfunction

    wire cpu_data = strobe && addr == 4'd10 && state == IDLE;
    sd_buffer buffer (
        .clk(clk), .we(engine_write || (cpu_data && write)), .addr(ptr),
        .d(engine_write ? engine_data : wdata), .q(word));

    // The nibble or bit now at the head of the word being sent.
    wire [3:0] head = wide ? shift[31:28] : {3'b111, shift[31]};

    always @(posedge clk) begin
        start <= 1'b0;
        if (rst) begin
            arg <= 32'd0;
            key <= 32'd0;
            cmd <= 20'd0;
            period <= PERIOD;
            sample <= 4'd1;
            timeout <= TIMEOUT;
        end else if (strobe && write) case (addr)
            4'd1: arg <= wdata;
            4'd2: if (state == IDLE) begin
                cmd <= wdata[19:0];
                start <= 1'b1;
            end
            4'd9: if (state == IDLE) begin
                period <= wdata[7:1] == 7'd0 ? 8'd2 : wdata[7:0];
                sample <= wdata[11:8];
            end
            4'd12: timeout <= wdata[27:0];
            4'd13: key <= wdata;
            default: ;
        endcase
        case (addr)
            4'd0: rdata <= "SDC1";
            4'd1: rdata <= arg;
            4'd2: rdata <= {12'd0, cmd};
            4'd3: rdata <= {10'd0, detect_in, cmd_in, dat_in, 3'd0, blocks,
                            e_busy, e_reject, e_crc, e_none, e_resp_crc, e_resp, e_refused,
                            state != IDLE || start};
            4'd4: rdata <= resp[39:8];
            4'd5: rdata <= resp[127:96];
            4'd6: rdata <= resp[95:64];
            4'd7: rdata <= resp[63:32];
            4'd8: rdata <= resp[31:0];
            4'd9: rdata <= {20'd0, sample, period};
            4'd10: rdata <= word;
            4'd11: rdata <= {21'd0, ptr};
            4'd12: rdata <= {4'd0, timeout};
            4'd13: rdata <= key;
            default: rdata <= 32'd0;
        endcase
    end

    // PTR moves a clock after an access, when `word` has been read.
    reg moved;
    always @(posedge clk) begin
        moved <= !rst && cpu_data;
        engine_write <= 1'b0;
        restart <= 1'b0;
        if (strobe && write && addr == 4'd11 && state == IDLE) ptr <= wdata[10:0];
        else if (moved || engine_write) ptr <= ptr + 11'd1;
        timer <= timer - 28'd1;
        if (timer == 28'd0) expired <= 1'b1;

        if (rst) begin
            state <= IDLE;
            d <= D_DONE;
            cmd_drive <= 1'b0;
            dat_drive <= 1'b0;
            cmd_q <= 1'b1;
            dat_q <= 4'hf;
            {e_refused, e_resp, e_resp_crc, e_none, e_crc, e_reject, e_busy} <= 7'd0;
            blocks <= 5'd0;
        end else case (state)
        IDLE: if (start) state <= CHECK;
        CHECK: begin
            {e_refused, e_resp, e_resp_crc, e_none, e_crc, e_reject, e_busy} <= {!permitted, 6'd0};
            blocks <= 5'd0;
            out <= {2'b01, index, arg};
            out_crc <= 7'd0;
            count <= lead ? 8'd80 : 8'd1;
            resp_on <= 1'b0;
            resp_done <= !want_resp;
            resp_left <= want136 ? 8'd136 : 8'd48;
            resp_crc <= 7'd0;
            ptr <= 11'd0;
            restart <= 1'b1;
            timer <= timeout;
            expired <= 1'b0;
            // Data out, and busy, follow the response; data in may overlap it.
            d <= want_data && !outward ? D_START : want_data || want_busy ? D_RESP : D_DONE;
            if (permitted) begin
                resp <= 136'd0;
                state <= LEAD;
            end else state <= IDLE;
        end
        LEAD: if (fall) begin
            count <= count - 8'd1;
            if (count == 8'd1) begin
                cmd_drive <= 1'b1;
                cmd_q <= out[39];
                out <= {out[38:0], 1'b0};
                out_crc <= crc7(out_crc, out[39]);
                count <= 8'd47;
                state <= SEND;
            end
        end
        SEND: if (fall) begin
            count <= count - 8'd1;
            if (count == 8'd0) begin
                cmd_drive <= 1'b0;
                cmd_q <= 1'b1;
                count <= 8'd200;
                state <= WAIT;
            end else if (count == 8'd1) cmd_q <= 1'b1;
            else if (count <= 8'd8) begin
                cmd_q <= out_crc[6];
                out_crc <= {out_crc[5:0], 1'b0};
            end else begin
                cmd_q <= out[39];
                out <= {out[38:0], 1'b0};
                out_crc <= crc7(out_crc, out[39]);
            end
        end
        WAIT: if (resp_done && d == D_DONE) begin
            count <= 8'd9;
            state <= TRAIL;
        end
        default: if (fall) begin        // TRAIL
            count <= count - 8'd1;
            if (count == 8'd1) begin
                state <= IDLE;
                ptr <= 11'd0;
            end
        end
        endcase

        if (state == WAIT && take_cmd && !resp_done) begin
            count <= count - 8'd1;
            if (resp_on || !cmd_in) begin
                resp_on <= 1'b1;
                resp <= {resp[134:0], cmd_in};
                resp_left <= resp_left - 8'd1;
                // All but the end bit, and in a long one the first byte.
                if (resp_left <= 8'd128 && resp_left != 8'd1) resp_crc <= crc7(resp_crc, cmd_in);
                if (resp_left == 8'd1) begin
                    resp_done <= 1'b1;
                    e_resp_crc <= resp_crc != 7'd0 || !cmd_in;
                end
            end else if (count == 8'd0) begin
                e_resp <= 1'b1;
                resp_done <= 1'b1;
            end
        end

        if (restart) begin
            for (n = 0; n < 4; n = n + 1) crc[n] <= 16'd0;
            crc_left <= 5'd16;
            left <= steps;
            bits <= 5'd0;
        end

        if (state == WAIT || state == SEND) case (d)
        // ---- from the card
        D_START: if (take_dat && !dat_in[0]) d <= D_BITS;
            else if (expired || e_resp) begin
                e_none <= 1'b1;
                d <= D_DONE;
            end
        D_BITS: if (take_dat) begin
            for (n = 0; n < 4; n = n + 1) crc[n] <= crc16(crc[n], dat_in[n]);
            shift <= shifted;
            bits <= bits + step;
            if (bits == (wide ? 5'd28 : 5'd31)) begin
                engine_write <= 1'b1;
                engine_data <= swap(shifted);
            end
            left <= left - 13'd1;
            if (left == 13'd1) d <= D_CRC;
        end
        D_CRC: if (take_dat) begin
            for (n = 0; n < 4; n = n + 1) crc[n] <= crc16(crc[n], dat_in[n]);
            crc_left <= crc_left - 5'd1;
            if (crc_left == 5'd0) begin         // the end bit
                blocks <= blocks + 5'd1;
                restart <= 1'b1;
                timer <= timeout;
                expired <= 1'b0;
                d <= last_block ? D_DONE : D_START;
`ifndef MUTANT_CRC
                if (!dat_in[0] || crc_bad[0] || (wide && (dat_in[3:1] != 3'b111 || crc_bad[3:1] != 3'd0))) begin
                    e_crc <= 1'b1;
                    d <= D_DONE;
                end
`endif
            end
        end
        // ---- to the card, or only its busy
        D_RESP: if (resp_done) begin
            gap <= 3'd4;
            timer <= timeout;
            expired <= 1'b0;
            d <= e_resp ? D_DONE : want_data ? D_GAP : D_BUSY;
        end
        D_GAP: if (fall) begin
            gap <= gap - 3'd1;
            if (gap == 3'd0) begin
                dat_drive <= 1'b1;
                dat_q <= wide ? 4'h0 : 4'he;    // the start bit
                shift <= swap(word);
                ptr <= ptr + 11'd1;
                d <= D_OUT;
            end
        end
        D_OUT: if (fall) begin
            dat_q <= head;
            for (n = 0; n < 4; n = n + 1) crc[n] <= crc16(crc[n], head[n]);
            bits <= bits + step;
            shift <= wide ? {shift[27:0], 4'd0} : {shift[30:0], 1'b0};
            left <= left - 13'd1;
            if (left == 13'd1) d <= D_OUT_CRC;
            if (bits == (wide ? 5'd28 : 5'd31)) begin
                shift <= swap(word);
                // After a block's last word, the next block's first stays put.
                if (left != 13'd1) ptr <= ptr + 11'd1;
            end
        end
        D_OUT_CRC: if (fall) begin
            dat_q <= {crc[3][15], crc[2][15], crc[1][15], crc[0][15]};
            if (!wide) dat_q[3:1] <= 3'b111;
`ifdef MUTANT_LANE
            dat_q[3] <= crc[2][15];
`endif
            for (n = 0; n < 4; n = n + 1) crc[n] <= {crc[n][14:0], 1'b0};
            crc_left <= crc_left - 5'd1;
            if (crc_left == 5'd1) d <= D_END;
        end
        D_END: if (fall) begin
            dat_q <= 4'hf;
            crc_left <= crc_left - 5'd1;
            if (crc_left != 5'd0) begin         // the end bit has been out
                dat_drive <= 1'b0;
                token <= 4'd0;
                gap <= 3'd0;
                timer <= timeout;
                expired <= 1'b0;
                d <= D_TOKEN;
            end
        end
        D_TOKEN: if (take_dat && !dat_in[0]) d <= D_VERDICT;
            else if (expired) begin
                e_none <= 1'b1;
                d <= D_DONE;
            end
        D_VERDICT: if (take_dat) begin          // three bits and an end bit
            token <= {token[2:0], dat_in[0]};
            gap <= gap + 3'd1;
            if (gap == 3'd3) begin
                gap <= 3'd4;
                if ({token[2:0], dat_in[0]} == 4'b0101) blocks <= blocks + 5'd1;
                else e_reject <= 1'b1;
                d <= D_BUSY;
            end
        end
        // DAT0 may take two clocks to go low.
        D_BUSY: if (take_dat) begin
            if (gap != 3'd0) gap <= gap - 3'd1;
            else if (dat_in[0]) begin
                restart <= 1'b1;
                gap <= 3'd4;
                d <= !want_data || e_reject || blocks[3:0] == cmd[19:16] + 4'd1 ? D_DONE : D_GAP;
            end
            if (expired) begin
                e_busy <= 1'b1;
                d <= D_DONE;
            end
        end
        default: ;
        endcase
    end
    wire unused = &{1'b0, resp[135], token[3]};
endmodule

// The registers at the pins.
module sd_pads (
    input  wire       clk,
    input  wire       ck, cmd, cmd_drive, dat_drive,
    input  wire [3:0] dat,
    output reg        sd_clk, cmd_o, cmd_oe, dat_oe,
    output reg  [3:0] dat_o,
    input  wire       cmd_i, detect,
    input  wire [3:0] dat_i,
    output reg        cmd_in, detect_in,
    output reg  [3:0] dat_in
);
    always @(posedge clk) begin
        sd_clk <= ck;
        cmd_o <= cmd;
        cmd_oe <= cmd_drive;
        dat_o <= dat;
        dat_oe <= dat_drive;
        cmd_in <= cmd_i;
        dat_in <= dat_i;
        detect_in <= detect;
    end
endmodule
`default_nettype wire
