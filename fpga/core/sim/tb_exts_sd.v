// SPDX-License-Identifier: GPL-3.0-or-later
// The SD host on its bus against a model of a card that keeps what is
// written to it.
`timescale 1ns/1ps
`default_nettype none
module tb;
    reg clk = 0; always #6.667 clk = ~clk;
    reg resetn = 0;
    integer seed = 1, checks = 0, bad = 0;
    reg [31:0] haddr = 0, hwdata = 0; reg [1:0] htrans = 0; reg hwrite = 0; reg [2:0] hsize = 2;
    wire [31:0] hrdata; wire hready, hresp;
    wire sck, co, coe, doe; wire [3:0] dout;
    reg card_cmd = 1, card_cmd_oe = 0, card_oe = 0; reg [3:0] card_dat = 4'hf;
    wire #1 cmd = coe ? co : card_cmd_oe ? card_cmd : 1'b1;
    wire [3:0] #1 dat = doe ? dout : card_oe ? card_dat : 4'hf;
    exts_sd dut (.clk(clk), .resetn(resetn), .haddr(haddr), .htrans(htrans), .hsel(1'b1),
        .hwrite(hwrite), .hsize(hsize), .hwdata(hwdata), .hready_in(hready), .hrdata(hrdata),
        .hready(hready), .hresp(hresp), .sd_clk(sck), .cmd_o(co), .cmd_oe(coe), .cmd_i(cmd),
        .dat_o(dout), .dat_oe(doe), .dat_i(dat), .detect(1'b1));

    task fail(input [255:0] what, input [31:0] got, input [31:0] want); begin
        bad = bad + 1;
        if (bad < 20) $display("%0t %0s: %h, expected %h", $time, what, got, want);
    end endtask
    task check(input [255:0] what, input [31:0] got, input [31:0] want); begin
        checks = checks + 1; if (got !== want) fail(what, got, want);
    end endtask

    // ---- the card. It launches 14 ns after the falling edge, or after the
    // rising one in high-speed mode, and samples on the rising edge.
    localparam BLOCKS = 32;
    reg [7:0] mem [0:BLOCKS*512-1];
    reg hs = 0, wide = 0;
    // 0 good, 1 silent, 2 a data bit wrong, 3 no data, 4 bad end bit, 5 block rejected,
    // 6 busy for ever, 7 no word on a block, 8 a response bit wrong
    integer mode = 0, at = 0, length = 512, count = 1, base = 0, busy_clocks = 0;
    reg long = 0, answers = 1, reading = 0, writing = 0, holds = 0;
    reg [135:0] answer; reg [47:0] in, last = 0; integer got = 0, clocks = 0, commands = 0;
    reg go = 0, active = 0; integer accepted = 0;
    function [15:0] c16(input [15:0] c, input x);
        c16 = {c[14:0], 1'b0} ^ ((c[15] ^ x) ? 16'h1021 : 16'h0);
    endfunction
    function [6:0] c7(input [6:0] c, input x);
        c7 = {c[5:0], 1'b0} ^ ((c[6] ^ x) ? 7'h09 : 7'h0);
    endfunction
    reg stop = 0;
    task launch; begin
        if (!stop) begin if (hs) @(posedge sck or posedge stop); else @(negedge sck or posedge stop); end
        #14;
    end endtask
    always @(posedge sck) begin
        clocks = clocks + 1;
        if (coe) begin
            in = {in[46:0], cmd}; got = got + 1;
            if (got == 48) begin last = in; commands = commands + 1; got = 0; go = 1; end
        end else if (got != 0) begin fail("command length", got, 48); got = 0; end
    end
    always @(posedge clk) begin
        if (doe && card_oe) fail("both drive DAT", 1, 0);
        if (coe && card_cmd_oe) fail("both drive CMD", 1, 0);
        if (doe && !writing) fail("DAT driven", 1, 0);
    end
    integer r, d, l, n, p; reg [15:0] c [0:3]; reg [3:0] nib; reg [7:0] y; reg good;
    task busy(input integer clks); begin
        launch; card_oe = 1; card_dat = 4'he;
        for (p = 0; p < clks && !stop; p = p + 1) launch;
        card_dat = 4'hf; launch; card_oe = 0;
    end endtask
    always @(posedge go) begin
        active = 1; stop = 0;
        fork
            if (mode != 1 && answers) begin
                repeat (2 + ($random(seed) & 31)) @(negedge sck);
                for (r = long ? 135 : 47; r >= 0; r = r - 1) begin
                    launch; card_cmd_oe = 1; card_cmd = answer[r] ^ (mode == 8 && r == 20);
                end
                launch; card_cmd_oe = 0;
                if (holds) busy(mode == 6 ? 1000000 : busy_clocks);
            end
            if (mode != 1 && reading) begin
                for (n = 0; n < count && !(mode == 3 && n == at); n = n + 1) begin
                    repeat (2 + ($random(seed) & 63)) launch;
                    launch; card_oe = 1; card_dat = wide ? 4'h0 : 4'he;
                    for (l = 0; l < 4; l = l + 1) c[l] = 0;
                    for (d = 0; d < length * (wide ? 2 : 8); d = d + 1) begin
                        y = mem[base + n * length + (wide ? d / 2 : d / 8)];
                        nib = wide ? (d[0] ? y[3:0] : y[7:4]) : {3'b111, y[7 - d % 8]};
                        for (l = 0; l < 4; l = l + 1) c[l] = c16(c[l], nib[l]);
                        if (mode == 2 && n == at && d == length) nib = nib ^ (wide ? 4'h4 : 4'h1);
                        launch; card_dat = nib;
                    end
                    for (d = 15; d >= 0; d = d - 1) begin
                        launch; card_dat = {c[3][d], c[2][d], c[1][d], c[0][d]};
                        if (!wide) card_dat[3:1] = 3'b111;
                    end
                    launch; card_dat = mode == 4 && n == at ? 4'he : 4'hf;
                    launch; card_oe = 0;
                    if ((mode == 2 || mode == 4) && n == at) n = count;
                end
            end
            if (mode != 1 && writing) begin : taking
                for (n = 0; n < count; n = n + 1) begin
                    while (!stop && !(sck && doe && !dat[0])) @(posedge sck or posedge stop);
                    if (stop) disable taking;
                    if (card_cmd_oe) fail("data before response", 1, 0);
                    if (wide && dat != 0) fail("start bits", dat, 0);
                    for (l = 0; l < 4; l = l + 1) c[l] = 0;
                    good = 1; y = 0;
                    for (d = 0; d < 512 * (wide ? 2 : 8); d = d + 1) begin
                        @(posedge sck);
                        y = wide ? {y[3:0], dat} : {y[6:0], dat[0]};
                        for (l = 0; l < 4; l = l + 1) c[l] = c16(c[l], dat[l]);
                        if (wide ? d[0] : d % 8 == 7) if (!(mode == 5 && n == at))
                            mem[base + n * 512 + (wide ? d / 2 : d / 8)] = y;
                    end
                    for (d = 15; d >= 0; d = d - 1) begin
                        @(posedge sck);
                        if (dat[0] != c[0][d]) good = 0;
                        if (wide && dat[3:1] != {c[3][d], c[2][d], c[1][d]}) good = 0;
                    end
                    @(posedge sck); if (!doe || dat[0] != 1 || (wide && dat != 15)) good = 0;
                    if (!good) fail("written CRC", 0, 1);
                    if (mode == 5 && n == at) good = 0;
                    if (mode == 7 && n == at) disable taking;
                    launch;
                    launch; card_oe = 1; card_dat = 4'he;
                    launch; card_dat = good ? 4'he : 4'hf;
                    launch; card_dat = good ? 4'hf : 4'he;
                    launch; card_dat = good ? 4'he : 4'hf;
                    launch; card_dat = 4'hf;
                    if (good) accepted = accepted + 1;
                    launch;
                    if (n[0]) begin card_oe = 0; launch; end    // busy may come a clock later
                    if (good) begin
                        card_oe = 1; card_dat = 4'he;
                        for (p = 0; p < (mode == 6 && n == at ? 1000000 : busy_clocks) && !stop; p = p + 1) launch;
                    end
                    card_dat = 4'hf; launch; card_oe = 0;
                    if (!good) n = count;
                end
            end
        join
        go = 0; active = 0;
    end

    // ---- the processor
    reg [31:0] q;
    task bus(input w, input [31:0] a, input [31:0] v); begin
        @(posedge clk); #1 haddr = a; hwrite = w; htrans = 2;
        @(posedge clk); while (!hready) @(posedge clk); #1 htrans = 0; hwdata = v; haddr = $random(seed);
        #1 while (!hready) @(posedge clk) #1;
        q = hrdata;
    end endtask
    task wr(input [3:0] a, input [31:0] v); bus(1, {26'd0, a, 2'd0}, v); endtask
    task rd(input [3:0] a); bus(0, {26'd0, a, 2'd0}, 0); endtask
    // Transfers back to back: each address goes with the data before it.
    reg [31:0] words [0:2047];
    task fill(input integer words_n); integer i; begin
        wr(11, 0);
        @(posedge clk); #1 haddr = 40; hwrite = 1; htrans = 2; @(posedge clk);
        for (i = 0; i < words_n; i = i + 1) begin
            #1 hwdata = words[i]; if (i == words_n - 1) htrans = 0;
            #1 while (!hready) @(posedge clk) #1;
            if (i != words_n - 1) @(posedge clk);
        end
    end endtask
    task drain(input integer words_n); integer i; begin
        wr(11, 0);
        @(posedge clk); #1 haddr = 40; hwrite = 0; htrans = 2; @(posedge clk);
        for (i = 0; i < words_n; i = i + 1) begin
            #1 if (i == words_n - 1) htrans = 0;
            #1 while (!hready) @(posedge clk) #1;
            words[i] = hrdata;
            if (i != words_n - 1) @(posedge clk);
        end
    end endtask

    // One command: kind 0 none, 1 read, 2 write, 3 busy only.
    integer i, cmds0, clk0, runs = 0; reg [31:0] arg, st; reg [6:0] crc; reg [135:0] e;
    task run(input [5:0] index, input [1:0] resp, input integer kind, input w, input integer blocks,
             input [1:0] size, input lead, input integer m, input integer where);
        integer done; begin
        if ($test$plusargs("trace")) $display("%0t run %0d: CMD%0d kind %0d mode %0d", $time, runs, index, kind, m);
        runs = runs + 1; mode = m; at = where; wide = w; long = resp[1]; answers = resp != 0;
        reading = kind == 1; writing = kind == 2; holds = kind == 3; count = blocks;
        length = size == 0 ? 512 : size == 1 ? 8 : 64;
        base = 512 * ($random(seed) & 15); busy_clocks = $random(seed) & 255; accepted = 0;
        arg = $random(seed);
        for (i = 0; i < 5; i = i + 1) answer = {answer[103:0], 32'd0} ^ {104'd0, $random(seed)};
        answer[long ? 135 : 47] = 0; answer[0] = 1; crc = 0;
        for (i = long ? 127 : 47; i >= 8; i = i - 1) crc = c7(crc, answer[i]);
        answer[7:1] = crc;
        if (kind == 2) begin
            for (i = 0; i < blocks * 128; i = i + 1) words[i] = $random(seed);
            fill(blocks * 128);
        end else if (kind == 1) for (i = 0; i < blocks * length; i = i + 1) mem[base + i] = $random(seed);
        cmds0 = commands; clk0 = clocks;
        wr(1, arg);
        wr(2, {12'd0, blocks[3:0] - 4'd1, 1'b0, size, kind == 3, lead, w, kind == 2, kind == 1 || kind == 2, resp, index});
        rd(3); check("running", q[0], 1);
        wr(2, 0); wr(11, 5); rd(10); rd(3);     // all ignored while it runs
        while (q[0]) rd(3);
        stop = 1;
        done = m == 0 || m == 8 || kind == 3 ? blocks : m == 1 ? 0 : where;
        if (kind == 2 && (m == 6)) done = where + 1;
        if (kind == 1 && (m == 2 || m == 4)) done = where + 1;
        if (kind == 0 || kind == 3) done = 0;
        st = 0;
        if (m == 1 && resp != 0) st[2] = 1;
        if (kind == 1 && (m == 1 || m == 3)) st[4] = 1;
        if (m == 2 || m == 4) st[5] = 1;
        if (m == 5) st[6] = 1;
        if (m == 6) st[7] = 1;
        if (m == 7) st[4] = 1;
        if (m == 8) st[3] = 1;
        st[12:8] = done;
        check("status", q[12:0], st[12:0]);
        e = m == 1 || resp == 0 ? 136'd0 : long ? answer : {88'd0, answer[47:0]};
        if (m == 8) e[20] = ~e[20];
        rd(4); check("response", q, e[39:8]);
        if (long) for (i = 0; i < 4; i = i + 1) begin rd(5 + i); check("long response", q, e[127 - 32 * i -: 32]); end
        rd(11); check("PTR", q, 0);
        while (active) #100;
        if (kind == 1 && done != 0) begin
            drain(done * length / 4);
            for (i = 0; i < done * length / 4; i = i + 1)
                if (!(m == 2 || m == 4) || i < where * length / 4) check("read data", words[i],
                    {mem[base+4*i+3], mem[base+4*i+2], mem[base+4*i+1], mem[base+4*i]});
        end
        if (kind == 2) begin
            check("blocks accepted", accepted, done);
            for (i = 0; i < done * 128; i = i + 1) check("written data",
                {mem[base+4*i+3], mem[base+4*i+2], mem[base+4*i+1], mem[base+4*i]}, words[i]);
        end
        check("commands", commands, cmds0 + 1);
        crc = 0; for (i = 47; i >= 8; i = i - 1) crc = c7(crc, last[i]);
        check("command high", last[47:16], {2'b01, index, arg[31:8]});
        check("command low", last[15:0], {arg[7:0], crc, 1'b1});
        checks = checks + 1;
        if (clocks - clk0 < 56 + (lead ? 80 : 0)) fail("clocks", clocks - clk0, 56);
    end endtask
    task speed(input integer period, input integer sample, input fast); begin
        hs = fast; wr(9, {20'd0, sample[3:0], period[7:0]});
    end endtask

`ifdef ONLY         // one speed, for a slow simulation
    localparam FIRST = `ONLY, LAST = `ONLY;
`else
    localparam FIRST = 0, LAST = 4;
`endif
    integer j, refused = 0;
    initial begin
        if ($value$plusargs("seed=%d", seed)) ;
        repeat (4) @(posedge clk); #1 resetn = 1;
        rd(0); check("ID", q, "SDC1");
        rd(9); check("CLOCK", q, 32'h1bc);
        rd(3); check("idle", q & 32'h1fff, 0);
        run(0, 0, 0, 0, 1, 0, 1, 0, 0);
        run(8, 1, 0, 0, 1, 0, 0, 0, 0);
        wr(12, 6000); rd(12); check("TIMEOUT", q, 6000);
        for (j = FIRST; j <= LAST; j = j + 1) begin
            // slow; 25 MHz, one clock after; 37.5 MHz high speed, two after; and between
            case (j)
                0: speed(8, 1, 0);
                1: speed(3, 1, 0);
                2: speed(2, 2, 1);
                3: speed(4, 1, 0);
                default: speed(3, 2, 1);
            endcase
            run(2, 2, 0, 0, 1, 0, 0, 0, 0);
            run(55, 1, 0, 0, 1, 0, 0, 1, 0);
            run(13, 1, 0, 0, 1, 0, 0, 8, 0);
            run(17, 1, 1, 0, 1, 0, 0, 0, 0);
            run(17, 1, 1, 1, 1, 0, 0, 0, 0);
            run(51, 1, 1, j & 1, 1, 1, 0, 0, 0);
            run(6, 1, 1, 1, 1, 2, 0, 0, 0);
            run(18, 1, 1, 1, 16, 0, 0, 0, 0);
            run(18, 1, 1, 1, 1 + ($random(seed) & 7), 0, 0, 0, 0);
            run(12, 1, 3, 1, 1, 0, 0, 0, 0);
            run(18, 1, 1, 1, 3, 0, 0, 2, 1);
            run(18, 1, 1, 0, 2, 0, 0, 2, 0);
            run(18, 1, 1, 1, 3, 0, 0, 3, 2);
            run(18, 1, 1, 1, 3, 0, 0, 4, 1);
            run(17, 1, 1, 1, 1, 0, 0, 1, 0);
            run(7, 1, 3, 1, 1, 0, 0, 6, 0);
            wr(13, "WRIT");
            run(24, 1, 2, 0, 1, 0, 0, 0, 0);
            run(24, 1, 2, 1, 1, 0, 0, 0, 0);
            run(25, 1, 2, 1, 16, 0, 0, 0, 0);
            run(25, 1, 2, 1, 1 + ($random(seed) & 7), 0, 0, 0, 0);
            run(25, 1, 2, 1, 3, 0, 0, 5, 1);
            run(25, 1, 2, 0, 2, 0, 0, 5, 0);
            run(25, 1, 2, 1, 3, 0, 0, 6, 1);
            run(25, 1, 2, 1, 3, 0, 0, 7, 2);
            run(24, 1, 2, 1, 1, 0, 0, 1, 0);
            run(25, 1, 2, 1, 2, 0, 0, 0, 0);
            wr(13, 0);
        end
        // Everything that can change a card is refused unclocked: writes
        // without the key, and the rest and data out whatever the key.
        writing = 0;
        for (j = 0; j < 256; j = j + 1) begin
            wr(13, j[7] ? "WRIT" : 0);
            clk0 = clocks;
            case (j[5:0])
                0, 2, 3, 6, 7, 8, 9, 10, 12, 13, 16, 17, 18, 41, 51, 55: st = j[6];
                24, 25: st = !j[7];
                default: st = 1;
            endcase
            if (st[0]) begin
                wr(2, {22'd0, j[6], j[6], 2'd1, j[5:0]});
                rd(3); while (q[0]) rd(3);
                check("refused", q[12:0], 2); refused = refused + 1;
                repeat (20) @(posedge clk);
                check("unclocked", clocks, clk0);
            end
        end
        // Bus errors, and that the slave is well after them.
        for (j = 0; j < 4; j = j + 1) begin
            @(posedge clk); #1 haddr = j == 0 ? 56 : j == 1 ? 64 : 1; hwrite = 1; htrans = 2; hsize = j == 3 ? 0 : 2;
            if (j == 3) haddr = 8;
            @(posedge clk); #1 htrans = 0; hwdata = 32'h40;
            check("wait", {hready, hresp}, 0); @(posedge clk); #1 check("error 1", {hready, hresp}, 1);
            @(posedge clk); #1 check("error 2", {hready, hresp}, 3); hsize = 2;
            rd(0); check("ID", q, "SDC1"); check("okay", hresp, 0);
        end
        speed(3, 1, 0);
        run(17, 1, 1, 1, 1, 0, 0, 0, 0);
        if (bad == 0 && checks > 4000 * (LAST - FIRST + 1) && refused > 150 && runs == 3 + 26 * (LAST - FIRST + 1)) $display("RESULT: PASS (%0d checks, %0d refused, %0d runs)", checks, refused, runs);
        else $display("RESULT: FAIL (%0d of %0d, %0d refused, %0d runs)", bad, checks, refused, runs);
        $finish;
    end
    initial begin #60000000 $display("RESULT: FAIL (watchdog)"); $finish; end
endmodule
`default_nettype wire
