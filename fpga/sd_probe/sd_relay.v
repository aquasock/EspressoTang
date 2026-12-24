// SPDX-License-Identifier: GPL-3.0-or-later
// One SD card transaction at a time, on request over a byte stream.
//
// Request, 9 bytes: 'C', index, argument (4, high first), flags, divider, length
//   flags 0  expect a 48-bit response       flags 3  data on DAT0-3, else DAT0
//         1  expect a 136-bit response      flags 4  80 clocks before it
//         2  expect one block of data
//   SD clock = clk / (2 * (divider + 1)); length in units of 8 bytes, 1 to 64
// Reply: 'R', status, response (17, the last bit received in the last byte's
//   bit 0), then the block, if one was asked for and began
//   status 0 no response, 1 no data, 2 data CRC or end bit wrong, 3 refused
// Request 'I': reply 'S', 'D', 'P', '1', pins {00, detect, cmd, dat[3:0]}
//
// It cannot change a card's contents: DAT has no driver here, and a command
// outside `allowed` is refused without a clock.
`default_nettype none
module sd_relay #(
    parameter integer RESPONSE_CLOCKS = 200,
    parameter integer DATA_TIMEOUT = 25_000_000     // clk cycles
) (
    input  wire       clk,
    input  wire       rst,
    input  wire       rx_valid,
    input  wire [7:0] rx_byte,
    output reg        tx_valid,
    output reg  [7:0] tx_byte,
    input  wire       tx_ready,
    output reg        sd_clk,
    output reg        cmd_out,
    output reg        cmd_oe,
    input  wire       cmd_in,
    input  wire [3:0] dat_in,
    input  wire       detect
);
    localparam [2:0] IDLE = 0, CHECK = 1, LEAD = 2, SEND = 3, WAIT = 4, TRAIL = 5, REPLY = 6, IDENT = 7;
    reg [2:0]  state;

    // The request.
    reg [3:0]  got;
    reg [7:0]  index, flags, divider, length;
    reg [31:0] arg;
    wire want48 = flags[0], want136 = flags[1], want_data = flags[2], wide = flags[3], lead = flags[4];
    wire want_resp = want48 | want136;

    reg allowed;
    always @* case (index)
        8'd0, 8'd2, 8'd3, 8'd6, 8'd7, 8'd8, 8'd9, 8'd10, 8'd12, 8'd13, 8'd16,
        8'd17, 8'd41, 8'd51, 8'd55: allowed = 1'b1;
`ifdef MUTANT_ALLOW
        8'd24: allowed = 1'b1;
`endif
        default: allowed = 1'b0;
    endcase

    // The clock. The card launches on a falling edge; its bits are taken at
    // the next one, a whole period later.
    reg [7:0] div_count;
    wire running = state == LEAD || state == SEND || state == WAIT || state == TRAIL;
    wire tick = running && div_count == 8'd0;
    wire fall = tick && sd_clk;
    reg  take, cmd_q;
    reg [3:0] dat_q;
    always @(posedge clk) begin
        cmd_q <= cmd_in;
        dat_q <= dat_in;
        if (rst || !running) begin
            sd_clk <= 1'b0;
            div_count <= divider;
            take <= 1'b0;
        end else begin
            take <= fall;
            div_count <= tick ? divider : div_count - 8'd1;
            if (tick) sd_clk <= ~sd_clk;
        end
    end

    function automatic [6:0] crc7(input [39:0] m);
        integer i;
        begin
            crc7 = 7'd0;
            for (i = 39; i >= 0; i = i - 1)
                crc7 = {crc7[5:0], 1'b0} ^ ((crc7[6] ^ m[i]) ? 7'h09 : 7'h00);
        end
    endfunction
    function automatic [15:0] crc16(input [15:0] c, input b);
        crc16 = {c[14:0], 1'b0} ^ ((c[15] ^ b) ? 16'h1021 : 16'h0000);
    endfunction

    reg [47:0]  out;
    reg [39:0]  msg;
    reg [7:0]   count;
    // The response.
    reg         resp_on, resp_done, no_resp;
    reg [7:0]   resp_left;
    reg [135:0] resp;
    // The block, which can begin before the response ends.
    localparam [1:0] D_START = 0, D_BITS = 1, D_CRC = 2, D_DONE = 3;
    reg [1:0]   d_state;
    reg         no_data, bad_data;
    reg [24:0]  d_timer;
    reg [12:0]  d_left;
    reg [4:0]   crc_left;
    reg [15:0]  crc [0:3];
    // Over the block and its CRC, a correct CRC comes to 0.
    wire [3:0] crc_hold = {|crc[3], |crc[2], |crc[1], |crc[0]};
    reg [7:0]   d_shift;
    reg [2:0]   d_bit;
    reg [8:0]   d_addr;
    reg         we;
    reg [8:0]   waddr;
    reg [7:0]   wdata;
    reg [7:0]   buffer [0:511];
    reg [7:0]   rdata;
    reg [9:0]   raddr;
    always @(posedge clk) begin
        if (we) buffer[waddr] <= wdata;
        rdata <= buffer[raddr[8:0]];
    end
    wire [9:0] bytes = {length[6:0], 3'b000};
    integer n;

    // The reply.
    reg [4:0] part;
    reg       fetch;
    wire refused = !allowed;
    wire [7:0] status = {4'd0, refused, bad_data, no_data, no_resp};
    reg refused_q;

    always @(posedge clk) begin
        we <= 1'b0;
        if (rst) begin
            state <= IDLE;
            got <= 4'd0;
            tx_valid <= 1'b0;
            tx_byte <= 8'd0;
            cmd_oe <= 1'b0;
            cmd_out <= 1'b1;
            divider <= 8'hff;
            refused_q <= 1'b0;
        end else case (state)
        IDLE: if (rx_valid) begin
            got <= got + 4'd1;
            case (got)
                4'd0: if (rx_byte == "I") begin
                    got <= 4'd0;
                    part <= 5'd0;
                    state <= IDENT;
                end else if (rx_byte != "C") got <= 4'd0;
                4'd1: index <= rx_byte;
                4'd2, 4'd3, 4'd4, 4'd5: arg <= {arg[23:0], rx_byte};
                4'd6: flags <= rx_byte;
                4'd7: divider <= rx_byte;
                default: begin
                    length <= rx_byte;
                    got <= 4'd0;
                    state <= CHECK;
                end
            endcase
        end
        CHECK: begin
            msg <= {2'b01, index[5:0], arg};
            resp <= 136'd0;
            {resp_on, resp_done, no_resp, no_data, bad_data} <= 5'd0;
            resp_left <= want136 ? 8'd136 : 8'd48;
            d_state <= want_data ? D_START : D_DONE;
            d_timer <= 25'd0;
            d_left <= wide ? {2'd0, bytes, 1'b0} : {bytes, 3'd0};
            crc_left <= 5'd16;
            d_bit <= 3'd0;
            d_addr <= 9'd0;
            for (n = 0; n < 4; n = n + 1) crc[n] <= 16'd0;
            part <= 5'd0;
            raddr <= 10'd0;
            fetch <= 1'b0;
            refused_q <= refused;
            count <= 8'd80;
            state <= refused ? REPLY : LEAD;
        end
        LEAD: begin
            out <= {msg, crc7(msg), 1'b1};
            if (!lead) count <= 8'd0;
            if (fall) begin
                if (count == 8'd0) begin
                    cmd_oe <= 1'b1;
                    cmd_out <= out[47];
                    out <= {out[46:0], 1'b1};
                    count <= 8'd47;
                    state <= SEND;
                end else count <= count - 8'd1;
            end
        end
        SEND: if (fall) begin
            cmd_out <= out[47];
            out <= {out[46:0], 1'b1};
            count <= count - 8'd1;
            if (count == 8'd0) begin
                cmd_oe <= 1'b0;
                count <= 8'd0;
                state <= WAIT;
            end
        end
        WAIT: begin
            if (take && want_resp && !resp_done) begin
                count <= count + 8'd1;
                if (resp_on || !cmd_q) begin
                    resp_on <= 1'b1;
                    resp <= {resp[134:0], cmd_q};
                    resp_left <= resp_left - 8'd1;
                    if (resp_left == 8'd1) resp_done <= 1'b1;
                end else if (count == RESPONSE_CLOCKS[7:0]) begin
                    no_resp <= 1'b1;
                    resp_done <= 1'b1;
                end
            end
            case (d_state)
            D_START: begin
                d_timer <= d_timer + 25'd1;
                if (take && !dat_q[0]) d_state <= D_BITS;
                else if (d_timer == DATA_TIMEOUT[24:0] || no_resp) begin
                    no_data <= 1'b1;
                    d_state <= D_DONE;
                end
            end
            D_BITS: if (take) begin
                for (n = 0; n < 4; n = n + 1) crc[n] <= crc16(crc[n], dat_q[n]);
                d_shift <= wide ? {d_shift[3:0], dat_q} : {d_shift[6:0], dat_q[0]};
                d_bit <= d_bit + (wide ? 3'd4 : 3'd1);
                if (d_bit == (wide ? 3'd4 : 3'd7)) begin
                    we <= 1'b1;
                    waddr <= d_addr;
                    wdata <= wide ? {d_shift[3:0], dat_q} : {d_shift[6:0], dat_q[0]};
                    d_addr <= d_addr + 9'd1;
                end
                d_left <= d_left - 13'd1;
                if (d_left == 13'd1) d_state <= D_CRC;
            end
            D_CRC: if (take) begin
                for (n = 0; n < 4; n = n + 1) crc[n] <= crc16(crc[n], dat_q[n]);
                crc_left <= crc_left - 5'd1;
                if (crc_left == 5'd0) begin     // the end bit
`ifndef MUTANT_CRC
                    bad_data <= !dat_q[0] || crc_hold[0]
                        || (wide && (dat_q[3:1] != 3'b111 || crc_hold[3:1] != 3'd0));
`endif
                    d_state <= D_DONE;
                end
            end
            default: ;
            endcase
            if ((resp_done || !want_resp) && d_state == D_DONE) begin
                count <= 8'd8;
                state <= TRAIL;
            end
        end
        TRAIL: if (fall) begin
            count <= count - 8'd1;
            if (count == 8'd0) state <= REPLY;
        end
        REPLY: if (tx_valid) begin
            if (tx_ready) tx_valid <= 1'b0;
            fetch <= 1'b0;
        end else if (part <= 5'd18) begin
            tx_valid <= 1'b1;
            part <= part + 5'd1;
            if (part == 5'd0) tx_byte <= "R";
            else if (part == 5'd1) tx_byte <= refused_q ? 8'h08 : status;
            else begin
                tx_byte <= resp[135:128];
                resp <= {resp[127:0], 8'd0};
            end
        end else if (!want_data || no_data || refused_q || raddr == bytes) state <= IDLE;
        else if (!fetch) fetch <= 1'b1;         // rdata follows raddr by a clock
        else begin
            tx_valid <= 1'b1;
            tx_byte <= rdata;
            raddr <= raddr + 10'd1;
        end
        IDENT: if (tx_valid) begin
            if (tx_ready) tx_valid <= 1'b0;
        end else if (part == 5'd5) state <= IDLE;
        else begin
            tx_valid <= 1'b1;
            part <= part + 5'd1;
            case (part)
                5'd0: tx_byte <= "S";
                5'd1: tx_byte <= "D";
                5'd2: tx_byte <= "P";
                5'd3: tx_byte <= "1";
                default: tx_byte <= {2'b00, detect, cmd_q, dat_q};
            endcase
        end
        endcase
    end
endmodule
`default_nettype wire
