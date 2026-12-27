// SPDX-License-Identifier: GPL-3.0-only
// ahb_relay in front of the sound unit, on a bus shared with a second slave
// that waits at random: every read, ERROR response and effect of a write is
// checked against a model, with transfers back to back and with gaps.
`timescale 1ns/1ps
module tb_ahb_relay;
    reg clk = 0; always #5 clk = ~clk;
    reg resetn = 0;
    integer seed = 1, checks = 0, errors = 0, errs_seen = 0, i;
    // the bus
    reg [11:0] haddr = 0; reg [1:0] htrans = 0; reg hwrite = 0, sel_other = 0;
    reg [2:0] hsize = 2; reg [31:0] hwdata = 0;
    wire [31:0] hrdata; wire a_ready, a_resp;
    reg o_ready = 1; integer o_wait = 0;
    wire hready = a_ready & o_ready;
    always @(posedge clk) begin                 // the other slave
        if (hready && sel_other && htrans[1]) begin
            o_wait = $random(seed) & 3; o_ready <= o_wait == 0;
        end else if (!o_ready) begin
            o_wait = o_wait - 1; o_ready <= o_wait <= 0;
        end
    end
    wire [11:0] sa; wire ss, sw, sr, se; wire [2:0] sz; wire [31:0] swd, srd;
    ahb_relay dut (.clk(clk), .resetn(resetn), .haddr(haddr), .htrans(htrans), .hsel(!sel_other),
        .hwrite(hwrite), .hsize(hsize), .hwdata(hwdata), .hready_in(hready), .hrdata(hrdata),
        .hready(a_ready), .hresp(a_resp), .s_haddr(sa), .s_hsel(ss), .s_hwrite(sw), .s_hsize(sz),
        .s_hwdata(swd), .s_hrdata(srd), .s_hready(sr), .s_hresp(se));
    i2s_out sound (.clk(clk), .resetn(resetn), .haddr(sa), .htrans(2'b10), .hsel(ss), .hwrite(sw),
        .hsize(sz), .hwdata(swd), .hready_in(sr), .hrdata(srd), .hready(sr), .hresp(se),
        .mclk(), .lrck(), .sclk(), .sdin(), .playing(), .speaker(), .audio_toggle(), .audio_left(), .audio_right(), .audio_rate_48k());

    // the model: playback stays off, so only writes change the level
    integer level = 0; reg rate = 0; reg [8:0] spk = 0;
    // the transfer in its data phase
    reg d_v = 0, d_o = 0, d_w = 0; reg [11:0] d_a = 0; reg [2:0] d_s = 0; reg [31:0] d_d = 0;
    reg last_resp = 0;
    task bad(input [8*24-1:0] what, input [31:0] got, input [31:0] want);
        begin errors = errors + 1; if (errors < 6) $display("%0s at %h: got %h want %h", what, d_a, got, want); end
    endtask
    wire [9:0] r = d_a[11:2];
    wire d_ok = d_s == 2 && d_a[1:0] == 0 && (d_w ? (r == 1 || r == 3 || r == 6 || r == 7) : (r <= 7 && r != 3));
    reg [31:0] want;
    always @(posedge clk) if (resetn) begin
        last_resp <= a_resp;
        if (a_resp && !(d_v && !d_o)) bad("stray ERROR", 1, 0);
        if (hready) begin
            if (d_v && !d_o) begin
                checks = checks + 1;
                if (a_resp != !d_ok) bad("response", a_resp, !d_ok);
                if (a_resp && !last_resp) bad("ERROR's first clock", 0, 1);
                if (a_resp) errs_seen = errs_seen + 1;
                if (d_ok && !d_w && r != 4) begin
                    want = r == 0 ? 32'h544e4132 : r == 2 ? level : r == 6 ? rate : r == 7 ? spk : 0;
                    if (hrdata !== want) bad("read", hrdata, want);
                end
                if (d_ok && d_w) case (r)
                    1: if (d_d[1]) level = 0;
                    3: if (level < 2048) level = level + 1;
                    6: rate = d_d[0];
                    7: spk = d_d[8] ? 256 : d_d[8:0];
                endcase
            end
            d_v <= htrans[1]; d_o <= sel_other; d_w <= hwrite; d_a <= haddr; d_s <= hsize;
        end
    end
    // the master: a new address phase each time the last is taken
    reg [31:0] next_d = 0;
    always @(posedge clk) if (resetn && hready) begin
        hwdata <= #1 htrans[1] ? next_d : $random(seed);
        d_d <= next_d;
        #1;
        htrans = ($random(seed) & 3) ? 2'b10 : 2'b00;
        sel_other = ($random(seed) & 3) == 0;
        hwrite = $random(seed);
        haddr = {5'd0, 3'($random(seed)), 2'd0};
        hsize = 2;
        case ($random(seed) & 15) 0: haddr[1:0] = 2; 1: hsize = 1; 2: haddr[8] = 1; default: ; endcase
        next_d = $random(seed); next_d[0] = haddr[4:2] >= 6 ? next_d[0] : 1'b0;     // never enable playback
        next_d[1] = ($random(seed) & 63) == 0;
    end
    initial begin
        if ($value$plusargs("seed=%d", i)) seed = i;
        repeat (5) @(posedge clk); #1 resetn = 1;
        repeat (60000) @(posedge clk);
        if (checks < 5000 || errs_seen < 200 || level < 2) begin errors = errors + 1; $display("too little tested: %0d %0d %0d", checks, errs_seen, level); end
        $display("%0d transfers, %0d ERRORs, %0d faults", checks, errs_seen, errors);
        $display("RESULT: %0s", errors ? "FAIL" : "PASS"); $finish;
    end
endmodule
