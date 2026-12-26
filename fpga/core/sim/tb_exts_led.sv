// SPDX-License-Identifier: GPL-3.0-only
// The LED's register behind its bus relay's timing: what is read, what is
// refused, and how long each colour is on in every whole cycle.
`timescale 1ns/1ps
module tb;
    reg clk = 0; always #5 clk = !clk;
    reg resetn = 0, hsel = 0, hwrite = 0;
    reg [11:0] haddr = 0; reg [2:0] hsize = 2; reg [31:0] hwdata = 0;
    wire [31:0] hrdata; wire hready, hresp, drive; wire [2:0] on;
`ifdef GATE
    localparam integer STEP = 500;
    exts_led dut (.*);
`else
    localparam integer STEP = 4;
    exts_led #(.STEP(STEP)) dut (.*);
`endif
    integer bad = 0;
    task check(input ok, input [8*24-1:0] what); if (ok !== 1) begin bad = bad + 1; $display("%t %0s", $time, what); end endtask

    reg refused; reg [31:0] got;
    task access(input w, input [11:0] a, input [2:0] size, input [31:0] d);
        begin
            @(posedge clk); #1 hsel = 1; hwrite = w; haddr = a; hsize = size;
            @(posedge clk); #1 hsel = 0; hwdata = d; haddr = $random; refused = hresp; got = hrdata;
            check(hready === !hresp, "ready against response");
            @(posedge clk); #1 hwdata = $random; check(hready && !hresp, "ready after");
        end
    endtask

    // Every cycle: the colours start together, and each is on for its level at once.
    integer n [0:2];
    function [7:0] level(input [23:0] c, input integer i); level = i == 2 ? c[23:16] : i == 1 ? c[15:8] : c[7:0]; endfunction
    task whole(input [23:0] want);      // from a start of a cycle, which a colour neither 0 nor 255 shows
        integer i, j;
        begin
            for (i = 0; i < 3; i = i + 1) n[i] = 0;
            for (i = 0; i < 255 * STEP; i = i + 1) begin
                for (j = 0; j < 3; j = j + 1) begin
                    if (on[j]) n[j] = n[j] + 1;
                    check(on[j] === (i < level(want, j) * STEP), "on at the wrong time");
                end
                @(posedge clk); #1;
            end
            for (j = 0; j < 3; j = j + 1) check(n[j] == level(want, j) * STEP, "on for the wrong time");
        end
    endtask

    integer i; reg [23:0] c, d;
    initial begin
        repeat (4) @(posedge clk); #1 check(on === 7 && drive === 0, "in reset"); resetn = 1;
        @(posedge clk); #1 check(drive === 1, "driven"); check(on === 7, "white first");
        access(0, 12'hc00, 2, 0); check(!refused && got == 32'h4c454431, "ID");
        access(0, 12'hc04, 2, 0); check(!refused && got == 32'h00ffffff, "white");
        access(1, 12'hc00, 2, 0); check(refused, "ID written");
        access(1, 12'hc08, 2, 0); check(refused, "past the end");
        access(0, 12'hc44, 2, 0); check(refused, "far past the end");
        access(1, 12'hc04, 0, 0); check(refused, "a byte");
        access(0, 12'hc06, 1, 0); check(refused, "a half");
        access(0, 12'hc04, 2, 0); check(got == 32'h00ffffff, "still white");
        repeat (3 * STEP * 255) begin @(posedge clk); #1 check(on === 7, "white throughout"); end
        // Find a cycle's start, then change the colour anywhere in it.
        access(1, 12'hc04, 2, 32'hff010203);
        access(0, 12'hc04, 2, 0); check(got == 32'h00010203, "top byte dropped");
        @(negedge on[0]); @(posedge on[0]); #1;
`ifdef GATE
        for (i = 0; i < 3; i = i + 1) begin
`else
        for (i = 0; i < 60; i = i + 1) begin
`endif
            c = i == 0 ? 24'h010203 : d;
            d = i == 0 ? 24'h00ff80 : i == 1 ? 24'hfe0001 : $random;
            fork
                whole(c);
                begin repeat (1 + ($urandom % (250 * STEP))) @(posedge clk); access(1, 12'hc04, 2, {8'h0, d}); end
            join
        end
        resetn = 0; repeat (2) @(posedge clk); #1 check(on === 7 && drive === 0, "white on reset"); resetn = 1;
        access(0, 12'hc04, 2, 0); check(got == 32'h00ffffff, "white after reset");
        if (bad == 0) $display("RESULT: PASS"); else $display("RESULT: FAIL %0d", bad); $finish;
    end
endmodule
