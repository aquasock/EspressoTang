// SPDX-License-Identifier: GPL-3.0-or-later
// sd_relay behind its UART against a model of a card.
`timescale 1ns/1ps
`default_nettype none
module tb;
    reg clk = 0; always #10 clk = ~clk;
    reg rst = 1;
    integer seed = 1, checks = 0, bad = 0, i, k;
    reg v = 0; reg [7:0] b = 0;
    wire tv; wire [7:0] tb_; reg tr = 0;
    wire sck, co, oe; reg card_cmd = 1, card_cmd_oe = 0; reg [3:0] card_dat = 4'hf;
    wire cmd = oe ? co : card_cmd_oe ? card_cmd : 1'b1;
    wire [3:0] dat = card_dat;
    sd_relay
`ifndef GATE
      #(.RESPONSE_CLOCKS(200), .DATA_TIMEOUT(20000))
`endif
      dut (.clk(clk), .rst(rst), .rx_valid(v), .rx_byte(b), .tx_valid(tv), .tx_byte(tb_),
        .tx_ready(tr), .sd_clk(sck), .cmd_out(co), .cmd_oe(oe), .cmd_in(cmd), .dat_in(dat), .detect(1'b0));

    // ---- the card: samples on the rising edge, launches 14 ns after the falling
    reg [47:0] in; integer got = 0, clocks = 0, commands = 0; reg [47:0] last = 0;
    integer mode = 0;   // 0 answer, 1 silent, 2 corrupt a data bit, 3 no data, 4 bad end bit
    reg wide = 0, long = 0; integer nbytes = 0, gap = 5, resp_gap = 3;
    reg [7:0] block [0:511]; reg [135:0] answer;
    reg go = 0;
    function [15:0] c16(input [15:0] c, input x);
        c16 = {c[14:0], 1'b0} ^ ((c[15] ^ x) ? 16'h1021 : 16'h0);
    endfunction
    function [6:0] c7(input [39:0] m); integer j; begin c7 = 0;
        for (j = 39; j >= 0; j = j - 1) c7 = {c7[5:0], 1'b0} ^ ((c7[6] ^ m[j]) ? 7'h09 : 7'h0); end
    endfunction
    always @(posedge sck) begin
        clocks = clocks + 1;
        if (oe) begin
            in = {in[46:0], cmd};
            got = got + 1;
            if (got == 48) begin last = in; commands = commands + 1; got = 0; go = 1; end
        end else if (got != 0) begin bad = bad + 1; $display("command of %0d bits", got); got = 0; end
    end
    task fall_drive_cmd(input x); begin @(negedge sck); #14 card_cmd_oe = 1; card_cmd = x; end endtask
    integer r, d, l; reg [15:0] c [0:3]; reg [3:0] nib; reg x;
    always @(posedge go) begin
        fork
            if (mode != 1) begin
                repeat (resp_gap) @(negedge sck);
                for (r = long ? 135 : 47; r >= 0; r = r - 1) fall_drive_cmd(answer[r]);
                @(negedge sck); #14 card_cmd_oe = 0;
            end
            if (mode != 1 && mode != 3 && nbytes != 0) begin
                repeat (gap) @(negedge sck);
                @(negedge sck); #14 card_dat = wide ? 4'h0 : 4'he;
                for (l = 0; l < 4; l = l + 1) c[l] = 0;
                for (d = 0; d < nbytes * (wide ? 2 : 8); d = d + 1) begin
                    if (wide) nib = d[0] ? block[d / 2][3:0] : block[d / 2][7:4];
                    else nib = {3'b111, block[d / 8][7 - d % 8]};
                    for (l = 0; l < 4; l = l + 1) c[l] = c16(c[l], nib[l]);
                    if (mode == 2 && d == nbytes) nib[wide ? 2 : 0] = ~nib[wide ? 2 : 0];
                    @(negedge sck); #14 card_dat = nib;
                end
                for (d = 15; d >= 0; d = d - 1) begin
                    @(negedge sck); #14 card_dat = {c[3][d], c[2][d], c[1][d], c[0][d]};
                    if (!wide) card_dat[3:1] = 3'b111;
                end
                @(negedge sck); #14 card_dat = mode == 4 ? 4'he : 4'hf;
                @(negedge sck); #14 card_dat = 4'hf;
            end
        join
        go = 0;
    end

    // ---- the PC
    task put(input [7:0] x); begin
        @(negedge clk); v = 1; b = x; @(negedge clk); v = 0; repeat (3) @(negedge clk);
    end endtask
    reg [7:0] y;
    task get; begin
        while (!tv) @(negedge clk);
        repeat ($random(seed) & 3) @(negedge clk);
        y = tb_; tr = 1; @(negedge clk); tr = 0;
    end endtask
    task want(input [7:0] e, input integer what); begin
        checks = checks + 1;
        if (y !== e) begin bad = bad + 1; if (bad < 12) $display("%0t check %0d: %02x, expected %02x", $time, what, y, e); end
    end endtask
    task try(input [5:0] index, input [2:0] kind, input w, input lead, input [7:0] div, input integer bytes, input integer m);
        reg [31:0] arg; integer cmds0, clk0; reg [135:0] e; reg [7:0] st; begin
        arg = $random(seed); wide = w; long = kind[1]; mode = m; nbytes = kind[2] ? bytes : 0;
        gap = 2 + ($random(seed) & 63); resp_gap = 2 + ($random(seed) & 31);
        for (k = 0; k < 512; k = k + 1) block[k] = $random(seed);
        for (k = 0; k < 5; k = k + 1) answer = {answer[103:0], 32'd0} ^ {104'd0, $random(seed)};
        answer[kind[1] ? 135 : 47] = 0; answer[0] = 1;
        if (kind[1:0] == 0) begin mode = m == 0 ? 0 : m; end
        cmds0 = commands; clk0 = clocks;
        put("C"); put({2'b0, index}); put(arg[31:24]); put(arg[23:16]); put(arg[15:8]); put(arg[7:0]);
        put({3'b0, lead, w, kind}); put(div); put(bytes / 8);
        get; want("R", 1);
        st = 0;
        if (m == 1) st = kind[2] ? 8'h03 : 8'h01;
        if (kind[2] && (m == 2 || m == 4)) st = 8'h04;
        if (kind[2] && m == 3) st = 8'h02;
        get; want(st, 2);
        e = m == 1 || kind[1:0] == 0 ? 136'd0 : kind[1] ? answer : {88'd0, answer[47:0]};
        for (k = 16; k >= 0; k = k - 1) begin get; want(e[k*8 +: 8], 3); end
        if (kind[2] && m != 1 && m != 3) for (k = 0; k < bytes; k = k + 1) begin
            get;
            if (m == 0 || m == 4) want(block[k], 4);
        end
        checks = checks + 3;
        if (commands != cmds0 + 1) begin bad = bad + 1; $display("%0d commands", commands - cmds0); end
        if (last !== {2'b01, index, arg, c7({2'b01, index, arg}), 1'b1}) begin bad = bad + 1; $display("command %h", last); end
        if (clocks - clk0 < 56 + (lead ? 80 : 0)) begin bad = bad + 1; $display("%0d clocks", clocks - clk0); end
        repeat (20) @(negedge clk);
        if (tv) begin bad = bad + 1; $display("reply too long"); end
    end endtask

    integer refused = 0, c0;
    initial begin
        if ($value$plusargs("seed=%d", seed)) ;
        repeat (4) @(negedge clk); rst = 0; repeat (4) @(negedge clk);
        put("x"); put("I"); get; want("S", 0); get; want("D", 0); get; want("P", 0); get; want("1", 0); get; want(8'h1f, 0);
        repeat (4) @(negedge clk);
        try(8, 1, 0, 1, 62, 8, 0);
        try(2, 2, 0, 0, 10, 8, 0);
        try(55, 1, 0, 0, 3, 8, 1);
        try(17, 5, 0, 0, 0, 512, 0);
        for (i = 0; i < 6; i = i + 1) try(17, 5, 1, 0, i & 1, 512, 0);
        try(51, 5, 1, 0, 0, 8, 0);
        try(6, 5, 0, 0, 1, 64, 0);
        try(17, 5, 1, 0, 0, 512, 2);
        try(17, 5, 0, 0, 0, 512, 2);
        try(17, 5, 1, 0, 0, 512, 4);
`ifndef GATE
        try(17, 5, 1, 0, 0, 512, 3);
`endif
        try(17, 5, 1, 0, 0, 512, 1);
        try(17, 5, 1, 0, 0, 512, 0);
        // Everything that can change a card, and the rest, is refused unclocked.
        for (i = 0; i < 256; i = i + 1) case (i)
            0, 2, 3, 6, 7, 8, 9, 10, 12, 13, 16, 17, 41, 51, 55: ;
            default: begin
                c0 = clocks;
                put("C"); put(i); repeat (4) put(0); put(8'h05); put(0); put(64);
                get; want("R", 5); get; want(8'h08, 6);
                for (k = 0; k < 17; k = k + 1) begin get; want(0, 7); end
                repeat (10) @(negedge clk);
                checks = checks + 1; refused = refused + 1;
                if (clocks != c0 || tv) begin bad = bad + 1; $display("%0d was not refused", i); end
            end
        endcase
        if (bad == 0 && checks > 5000 && refused == 241) $display("RESULT: PASS (%0d checks)", checks);
        else $display("RESULT: FAIL (%0d of %0d, %0d refused)", bad, checks, refused);
        $finish;
    end
    initial begin #40000000 $display("RESULT: FAIL (watchdog)"); $finish; end
endmodule
`default_nettype wire
