// SPDX-License-Identifier: GPL-3.0-only
// The memory test alone against a perfect memory whose port is ready always,
// or at random (+pace=1), so its READs come back to back as ddr3_ctl seldom
// takes them: every pass must make exactly 2^R random READs, with no error.
`timescale 1ns/1ps
`default_nettype none
module tb_bist;
    localparam R = 5, N = 5;
    reg clk = 0; always #5 clk = ~clk;
    reg rst = 1, ready = 1, rv = 0;
    reg [255:0] rd = 0;
    wire valid, we, err; wire [24:0] addr; wire [255:0] wd; wire [31:0] wm;
    wire [3:0] state; wire [15:0] passes;
    ddr3_bist #(.N_LOG2(N), .R_LOG2(R)) dut (.pclk(clk), .rst(rst), .clr(1'b0), .cmd_valid(valid),
        .cmd_ready(ready), .cmd_we(we), .cmd_addr(addr), .cmd_wdata(wd), .cmd_wmask(wm),
        .rdata_valid(rv), .rdata_data(rd), .state(state), .passes(passes), .n_written(), .n_checked(),
        .lane_err(), .err_seen(err), .err_addr(), .err_diff(), .pin_err(), .beat_err(), .elog(), .n_log());
    reg [255:0] mem [0:(1<<N)-1];
    integer pace = 0, seed = 1, reads = 0, last = 0, pairs = 0, bad = 0, b, l;
    reg was = 0; reg [15:0] p_seen = 0;
    always @(posedge clk) begin
        rv <= valid && ready && !we && !rst;
        rd <= mem[addr[N-1:0]];
        if (valid && ready && we)
            for (b = 0; b < 8; b = b + 1) for (l = 0; l < 4; l = l + 1)
                if (!wm[4*b+l]) mem[addr[N-1:0]][32*b+8*l +: 8] <= wd[32*b+8*l +: 8];
        if (valid && ready && state == 5) begin
            reads = reads + 1;
            if (was && reads == (1 << R)) pairs = pairs + 1;    // the last two back to back
            was = 1;
        end else was = 0;
        if (passes != p_seen) begin
            if (reads != (1 << R)) begin bad = bad + 1; if (bad < 4) $display("pass %0d made %0d random READs", passes, reads); end
            reads = 0; p_seen <= passes;
        end
        #1 ready = pace == 0 || ($random(seed) & 1);
    end
    initial begin
        if ($value$plusargs("pace=%d", pace)) ;
        repeat (4) @(posedge clk); #2 rst = 0;
        wait (passes == 200);
        $display("%0d passes, %0d with the last two READs back to back, %0d wrong, err %b", passes, pairs, bad, err);
        $display("RESULT: %0s", bad == 0 && !err && pairs > 20 ? "PASS" : "FAIL"); $finish;
    end
    initial begin #5000000 $display("RESULT: FAIL timeout"); $finish; end
endmodule
`default_nettype wire
