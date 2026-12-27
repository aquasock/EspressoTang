// SPDX-License-Identifier: GPL-3.0-only
// i2s_out with spk_out behind it, each heard as its chip hears it: data and LRCK as
// SCLK rises, a word one SCLK after LRCK changes. The DAC must get every pair in
// order, and the speaker the mean of the same pair at its level, a frame later and in
// both channels; the levels are set through the register, one above its most too.
`timescale 1ns/1ps
module tb_spk_out;
    reg clk = 0; always #5 clk = ~clk;
    reg resetn = 0;
    reg [11:0] haddr = 0; reg [1:0] htrans = 0; reg hwrite = 0; reg [31:0] hwdata = 0;
    wire [31:0] hrdata; wire hready, hresp, mclk, lrck, sclk, sdin, playing, toggle, spk;
    wire [8:0] speaker; wire [15:0] left, right;
    i2s_out sound (.clk(clk), .resetn(resetn), .haddr(haddr), .htrans(htrans), .hsel(1'b1),
        .hwrite(hwrite), .hsize(3'd2), .hwdata(hwdata), .hready_in(hready), .hrdata(hrdata),
        .hready(hready), .hresp(hresp), .mclk(mclk), .lrck(lrck), .sclk(sclk), .sdin(sdin),
        .playing(playing), .speaker(speaker), .audio_toggle(toggle), .audio_left(left),
        .audio_right(right), .audio_rate_48k());
    spk_out dut (.clk(clk), .resetn(resetn), .sclk(sclk), .lrck(lrck), .toggle(toggle),
        .left(left), .right(right), .level(speaker), .sdin(spk));

    integer errors = 0, seed = 1, i, n, k;
    task bad(input [8*32-1:0] what, input [31:0] got, input [31:0] want);
        begin errors = errors + 1; if (errors < 10) $display("%0s: got %h want %h at %0t", what, got, want, $time); end
    endtask
    task put(input [11:0] a, input [31:0] d);
        begin
            @(posedge clk); #1 haddr = a; htrans = 2; hwrite = 1;
            @(posedge clk); #1 htrans = 0; hwrite = 0; hwdata = d;
            @(posedge clk); #1;
            if (hresp) bad("ERROR", a, 0);
        end
    endtask
    task get(input [11:0] a, input [31:0] want);
        begin
            @(posedge clk); #1 haddr = a; htrans = 2; hwrite = 0;
            @(posedge clk); #1 htrans = 0;
            if (hresp || hrdata !== want) bad("register", hrdata, want);
        end
    endtask

    // the speaker's data must not change near the edge that samples it
    integer still = 0; reg spk_q = 0;
    always @(posedge clk) begin still <= spk !== spk_q ? 0 : still + 1; spk_q <= spk; end
    always @(posedge sclk) if (resetn && still < 8) bad("set-up", still, 8);
    always @(negedge sclk) if (resetn && still < 8) bad("hold", still, 8);

    // both receivers
    reg [31:0] dac_word = 0, spk_word = 0, dac [0:2047]; reg [15:0] amp_l [0:2047], amp_r [0:2047];
    reg [15:0] dac_l = 0, spk_l = 0; reg was = 0; integer bits = 0, frames = 0;
    always @(posedge sclk) if (resetn) begin
        if (lrck != was) begin
            if (sdin || spk) bad("delay bit", {sdin, spk}, 0);
            if (!was) begin dac_l = dac_word[31:16]; spk_l = spk_word[31:16]; end
            else if (bits == 32) begin
                dac[frames] = {dac_l, dac_word[31:16]}; amp_l[frames] = spk_l; amp_r[frames] = spk_word[31:16];
                frames = frames + 1;
            end
            was = lrck; bits = 1; dac_word = 0; spk_word = 0;
        end else begin
            if (bits > 16 && (sdin || spk)) bad("padding", {sdin, spk}, 0);
            if (bits <= 16) begin dac_word[32 - bits] = sdin; spk_word[32 - bits] = spk; end
            bits = bits + 1;
        end
    end

    reg [31:0] pair [0:199];
    reg [8:0] levels [0:5];
    integer from, set; reg signed [31:0] mean;
    initial begin
        levels[0] = 256; levels[1] = 1; levels[2] = 0; levels[3] = 100; levels[4] = 255; levels[5] = 256;
        repeat (5) @(posedge clk); #1 resetn = 1;
        get(12'h000, 32'h544e4132);
        get(12'h01c, 0);
        if (playing) bad("playing", 1, 0);
        for (k = 0; k < 6; k = k + 1) begin
            put(12'h01c, k == 5 ? 32'h1ff : levels[k]);
            get(12'h01c, levels[k]);
            for (i = 0; i < 200; i = i + 1) pair[i] = $random(seed);
            pair[0] = 32'h7fff7fff; pair[1] = 32'h80008000; pair[2] = 32'h7fff8000; pair[3] = 32'hffff0000;
            pair[4] = 32'h00010001; pair[5] = 32'hffffffff; pair[199] = 32'h12345678;
            for (i = 0; i < 200; i = i + 1) put(12'h00c, pair[i]);
            n = frames;
            put(12'h004, 1);
            if (!playing) bad("playing", 0, 1);
            repeat (206 * 1536) @(posedge clk);
            put(12'h004, 0);
            from = -1;
            for (i = n; i < frames; i = i + 1) if (from < 0 && dac[i] == pair[0]) from = i;
            if (from < 0 || from + 201 > frames) bad("not heard", from, frames);
            else for (i = 0; i < 200; i = i + 1) begin
                if (dac[from + i] !== pair[i]) bad("the DAC's", dac[from + i], pair[i]);
                mean = ($signed(pair[i][31:16]) + $signed(pair[i][15:0])) * $signed({1'b0, levels[k]});
                mean = mean >>> 9;
                if (amp_l[from + i + 1] !== mean[15:0]) bad("the speaker's", amp_l[from + i + 1], mean[15:0]);
                if (amp_r[from + i + 1] !== mean[15:0]) bad("its other channel", amp_r[from + i + 1], mean[15:0]);
            end
        end
        $display("%0d frames, %0d faults", frames, errors);
        $display("RESULT: %0s", errors ? "FAIL" : "PASS"); $finish;
    end
endmodule
