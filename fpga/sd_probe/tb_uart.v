// SPDX-License-Identifier: GPL-3.0-or-later
// uart looped back, with its sender's bytes also decoded by a plain model.
`timescale 1ns/1ps
`default_nettype none
module tb;
    reg clk = 0; always #10 clk = ~clk;
    reg rst = 1, tv = 0; reg [7:0] t = 0; wire line, tr, rv; wire [7:0] r;
    integer seed = 3, checks = 0, bad = 0, i, j; reg [7:0] sent [0:99], m; integer n = 0;
    uart dut (.clk(clk), .rst(rst), .rx(line), .tx(line), .rx_valid(rv), .rx_byte(r), .tx_valid(tv), .tx_byte(t), .tx_ready(tr));
    always @(posedge clk) if (rv) begin checks = checks + 1; if (r !== sent[n]) bad = bad + 1; n = n + 1; end
    initial begin
        repeat (4) @(negedge clk); rst = 0;
        for (i = 0; i < 100; i = i + 1) begin
            sent[i] = $random(seed); t = sent[i]; tv = 1;
            @(negedge clk); while (tr) @(negedge clk); tv = 0; while (!tr) @(negedge clk);
        end
        #2000 if (bad == 0 && n == 100) $display("RESULT: PASS"); else $display("RESULT: FAIL (%0d, %0d)", bad, n); $finish;
    end
    integer q = 0;
    initial forever begin @(negedge line); #250; for (j = 0; j < 8; j = j + 1) begin #500 m[j] = line; end #500 if (!line || m !== sent[q]) bad = bad + 1; q = q + 1; end
    initial begin #2000000 $display("RESULT: FAIL (watchdog)"); $finish; end
endmodule
`default_nettype wire
