// SPDX-License-Identifier: GPL-3.0-only
// The I2C controller behind its bus relay, with a clock chip and a Wii
// controller on one bus: random transfers to both against a model, then what
// goes wrong on a cable. The bus's own rules are checked throughout.
`timescale 1ns/1ps

// A device with 256 registers. WII makes it stretch the clock, send only ff
// until it is woken, and only ff unless STOP and 150 us came before the read.
module device #(parameter [6:0] ADDRESS = 7'h68, parameter WII = 0) (
    input wire scl, input wire sda, input wire here,
    output wire scl_low, output wire sda_low
);
    reg [7:0] mem [0:255];
    reg [7:0] in = 0, at = 0, out = 0;
    reg pull_sda = 0, pull_scl = 0, talking = 0, mine = 0, active = 0, stopped = 0, good = 0;
    reg f0 = 0, fb = 0;
    integer n = 0, bytes = 0, hold = 0, seed = 7, blanks = 0;
    real stop_at = 0;
    assign sda_low = pull_sda && here, scl_low = pull_scl && here;
    wire awake = !WII || (f0 && fb);
    always @(here) if (!here) begin active = 0; pull_sda = 0; pull_scl = 0; f0 = 0; fb = 0; end
    always @(negedge sda) if (scl === 1 && here) begin
        good = !WII || (stopped && $realtime - stop_at > 150_000);
        n = 0; bytes = 0; active = 1; mine = 0; talking = 0; pull_sda = 0;
    end
    always @(posedge sda) if (scl === 1 && here) begin
        active = 0; stopped = 1; stop_at = $realtime; pull_sda = 0;
    end
    reg answer = 1;
    always @(posedge scl) if (active) begin
        if (n < 8) in = {in[6:0], sda}; else answer = sda;
        n = n + 1;
    end
    always @(negedge scl) if (active) begin
        if (n == 8) begin                       // the acknowledgement's clock comes
            if (!talking) begin
                if (bytes == 0) begin
                    mine = in[7:1] == ADDRESS; 
                    if (!mine) active = 0;
                end else if (bytes == 1) begin at = in; stopped = 0; end
                else begin
                    if (WII && at == 8'hf0 && in == 8'h55) f0 = 1;
                    if (WII && at == 8'hfb && in == 8'h00) fb = 1;
                    mem[at] = in; at = at + 1;
                end
                if (active) begin
                    if (WII) begin
                        pull_scl = 1; hold = 1000 * ($random(seed) & 63);
                        #(hold + 500) pull_sda = 1; #500 pull_scl = 0;
                    end else #300 pull_sda = 1;
                end
            end else #300 pull_sda = 0;
        end else if (n == 9) begin
            n = 0; bytes = bytes + 1;
            if (bytes == 1 && in[0]) begin talking = 1; answer = 0; end
            if (talking && !answer) begin
                out = awake && good ? mem[at] : 8'hff;
                if (!(awake && good)) blanks = blanks + 1;
                at = at + 1;
            end else if (talking) begin talking = 0; active = 0; end
            #300 pull_sda = talking && !out[7];
        end else if (talking && n > 0) begin
            #300 pull_sda = !out[7 - n];
        end
    end
endmodule

module tb_exts_i2c;
    // The netlist has the core's own clock and counts; otherwise a slower clock,
    // with the same times on the bus.
`ifdef GATE
    reg clk = 0; always #6.667 clk = ~clk;
    localparam ROUNDS = 8, NEEDLE = 30;
`else
    reg clk = 0; always #50 clk = ~clk;
    localparam ROUNDS = 200, NEEDLE = 250;
`endif
    reg resetn = 0;
    integer seed = 1, checks = 0, errors = 0, i, j, n, op, slow = 0;
    reg [11:0] haddr = 0; reg [1:0] htrans = 0; reg hwrite = 0; reg [2:0] hsize = 2; reg [31:0] hwdata = 0;
    wire [31:0] hrdata; wire hready, hresp;
    wire [11:0] sa; wire ss, sw, sr, se; wire [2:0] sz; wire [31:0] swd, srd;
    ahb_relay relay (.clk(clk), .resetn(resetn), .haddr(haddr), .htrans(htrans), .hsel(1'b1),
        .hwrite(hwrite), .hsize(hsize), .hwdata(hwdata), .hready_in(hready), .hrdata(hrdata),
        .hready(hready), .hresp(hresp), .s_haddr(sa), .s_hsel(ss), .s_hwrite(sw), .s_hsize(sz),
        .s_hwdata(swd), .s_hrdata(srd), .s_hready(sr), .s_hresp(se));
    wire scl_low, sda_low, scl_pin, sda_pin;
    reg [63:0] got = 0;
`ifdef GATE
    exts_i2c dut (
`else
    exts_i2c #(.QUARTER(25), .STRETCH(10_000)) dut (
`endif
        .clk(clk), .resetn(resetn), .haddr(sa), .hsel(ss), .hwrite(sw), .hsize(sz),
        .hwdata(swd), .hrdata(srd), .hready(sr), .hresp(se),
        .scl_low(scl_low), .sda_low(sda_low), .scl_in(scl_pin), .sda_in(sda_pin));

    // the bus, with a slow rise and, in the pins' view, needles
    reg clock_here = 1, wii_here = 1, empty = 0, hold_scl = 0, needle = 0;
    integer stuck = 0;                              // clocks until a hung device lets SDA go
    wire c_scl, c_sda, w_scl, w_sda;
    wire scl_pull = scl_low | c_scl | w_scl | hold_scl | empty;
    wire sda_pull = sda_low | c_sda | w_sda | (stuck != 0) | empty;
    wire #(1200, 20) scl = !scl_pull;
    wire #(1200, 20) sda = !sda_pull;
    assign scl_pin = scl ^ needle, sda_pin = sda ^ needle;
    device #(7'h68, 0) rtc (scl, sda, clock_here, c_scl, c_sda);
    device #(7'h52, 1) wii (scl, sda, wii_here, w_scl, w_sda);
    always @(negedge scl) if (stuck != 0) stuck = stuck - 1;
    always begin #(3000 + ($random(seed) & 4095)) needle = 1; #NEEDLE needle = 0; end

    // the bus's timing, in standard mode
    real rose = 0, fell = 0, started = 0, stopped = 0;
    reg quiet = 1;                                  // while the bus is broken on purpose
    task rule(input ok, input [8*20-1:0] what); if (!ok && !quiet && resetn) begin
        errors = errors + 1; if (errors < 9) $display("%0t: %0s", $time, what); end endtask
    always @(posedge scl) begin rule($realtime - fell > 4700, "SCL low too short"); rose = $realtime; end
    always @(negedge scl) begin rule($realtime - rose > 4000, "SCL high too short");
        rule($realtime - started > 4000, "START held too short"); fell = $realtime; end
    always @(negedge sda) if (scl) begin rule($realtime - stopped > 4700, "bus free too short"); started = $realtime; end
    always @(posedge sda) if (scl) begin rule($realtime - rose > 4000, "STOP too soon"); stopped = $realtime; end

    task bus(input w, input [11:0] a, input [31:0] d, output [31:0] q, output e);
        begin
            @(negedge clk); htrans = 2; hwrite = w; haddr = a; @(posedge clk); while (!hready) @(posedge clk);
            @(negedge clk); htrans = 0; hwdata = d; @(posedge clk); while (!hready) @(posedge clk);
            q = hrdata; e = hresp;
        end
    endtask
    reg [31:0] q; reg e;
    reg [5:0] status;
    task check(input ok, input [8*28-1:0] what); begin
        checks = checks + 1;
        if (!ok) begin errors = errors + 1; if (errors < 9) $display("%0t: %0s (status %b, data %h)", $time, what, status, got); end
    end endtask
    // one command to its end, and the bytes in the order they came
    task run(input [1:0] what, input [6:0] dev, input [7:0] r, input [3:0] len, input [63:0] d);
        begin
            if (what == 1) begin bus(1, 12'h80c, d[31:0], q, e); bus(1, 12'h810, d[63:32], q, e); end
            bus(1, 12'h804, {6'd0, what, 4'd0, len, r, 1'b0, dev}, q, e);
            status = 1; j = 0;
            while (status[0] && j < 60000) begin bus(0, 12'h808, 0, q, e); status = q[5:0]; j = j + 1; end
            if (status[0]) begin errors = errors + 1; $display("still busy"); end
            bus(0, 12'h80c, 0, q, e); got[31:0] = q; bus(0, 12'h810, 0, q, e); got[63:32] = q;
            if (what == 0) got = got >> (8 * (8 - len));
        end
    endtask
    reg [7:0] model [0:511];
    reg [63:0] want, d;
    reg which; reg [7:0] r;
    initial begin
        if ($value$plusargs("seed=%d", i)) seed = i;
        for (i = 0; i < 256; i = i + 1) begin
            model[i] = $random(seed); rtc.mem[i] = model[i];
            model[256 + i] = $random(seed); wii.mem[i] = model[256 + i];
        end
        repeat (5) @(posedge clk); #1 resetn = 1; #20000 quiet = 0;
        // the registers
        bus(0, 12'h800, 0, q, e); check(q == "I2C1" && !e, "ID");
        bus(0, 12'h804, 0, q, e); check(e, "COMMAND read");
        bus(1, 12'h800, 0, q, e); check(e, "ID written");
        bus(1, 12'h808, 0, q, e); check(e, "STATUS written");
        bus(0, 12'h814, 0, q, e); check(e, "past the end");
        bus(0, 12'h908, 0, q, e); check(e, "far past the end");
        hsize = 1; bus(0, 12'h808, 0, q, e); check(e, "half a word"); hsize = 2;
        bus(0, 12'h808, 0, q, e); check(!e && q == 32'h30, "both lines high at rest");
        // asleep, then woken
        run(0, 7'h52, 8'hfa, 6, 0); check(status == 6'h30 && got[47:0] == 48'hffffffffffff, "asleep");
        run(1, 7'h52, 8'hf0, 1, 64'h55); check(status == 6'h30, "wake 1"); model[256 + 8'hf0] = 8'h55;
        run(1, 7'h52, 8'hfb, 1, 0); check(status == 6'h30, "wake 2"); model[256 + 8'hfb] = 0;
        wii.blanks = 0;
        for (i = 0; i < ROUNDS; i = i + 1) begin
            which = $random(seed); r = $random(seed); n = 1 + ($random(seed) & 7); d = {$random(seed), $random(seed)};
            op = ($random(seed) & 3) == 0;
            if (op && which && (r > 8'he0)) r = r - 8'h40;
            want = 0;
            for (j = 0; j < n; j = j + 1) begin
                if (op) model[{which, 8'(r + j)}] = d[8 * j +: 8];
                want[8 * j +: 8] = model[{which, 8'(r + j)}];
            end
            run(op, which ? 7'h52 : 7'h68, r, n, d);
            check(status == 6'h30, "a good transfer");
            if (!op) check(got == want, "bytes read");
        end
        check(wii.blanks == 0, "the Wii sent blanks");
        for (i = 0; i < 256; i = i + 1) if (rtc.mem[i] !== model[i] || wii.mem[i] !== model[256 + i]) begin
            errors = errors + 1; if (errors < 9) $display("register %h is wrong", i); end
        // a command and data while one runs change nothing
        bus(1, 12'h804, {8'd0, 4'd0, 4'd4, 8'h10, 8'h68}, q, e);
        bus(1, 12'h804, {8'd1, 4'd0, 4'd4, 8'h20, 8'h68}, q, e);
        status = 1; while (status[0]) begin bus(0, 12'h808, 0, q, e); status = q[5:0]; end
        bus(0, 12'h810, 0, q, e);
        check(q == {model[8'h13], model[8'h12], model[8'h11], model[8'h10]} && rtc.mem[8'h20] == model[8'h20], "busy");
        // nobody there, for a read and a write
        run(0, 7'h21, 0, 1, 0); check(status == 6'h32, "nobody, read");
        run(1, 7'h21, 0, 1, 0); check(status == 6'h32, "nobody, write");
        quiet = 1;
        wii_here = 0; run(0, 7'h52, 0, 6, 0); check(status == 6'h32, "unplugged");
        run(0, 7'h68, 8'h40, 8, 0); check(status == 6'h30 && got[7:0] == model[8'h40], "the clock alone");
        wii_here = 1; run(0, 7'h52, 0, 6, 0); check(status == 6'h30 && got[47:0] == 48'hffffffffffff, "asleep again");
        // unplugged while it holds the clock
        run(1, 7'h52, 8'hf0, 1, 64'h55); run(1, 7'h52, 8'hfb, 1, 0);
        bus(1, 12'h804, {8'd0, 4'd0, 4'd8, 8'h00, 8'h52}, q, e);
        wait (w_scl); #100 wii_here = 0;
        status = 1; while (status[0]) begin bus(0, 12'h808, 0, q, e); status = q[5:0]; end
        check(status[3:0] == 2, "gone in the middle"); wii_here = 1;
        // an empty port, whose lines the dock pulls low
        empty = 1; clock_here = 0; wii_here = 0; #20000 run(0, 7'h68, 0, 7, 0); check(status == 6'h04, "empty port");
        empty = 0; clock_here = 1; wii_here = 1; #20000 run(0, 7'h68, 8'h40, 1, 0); check(status == 6'h30 && got[7:0] == model[8'h40], "plugged in");
        // SCL held for good while SDA is driven low
        bus(1, 12'h804, {8'd0, 4'd0, 4'd8, 8'h00, 8'h68}, q, e);
        wait (sda_low && scl_low); hold_scl = 1;
        status = 1; while (status[0]) begin bus(0, 12'h808, 0, q, e); status = q[5:0]; end
        check(status == 6'h24 && !scl_low && !sda_low, "SCL held");
        hold_scl = 0; #20000;
        run(0, 7'h68, 8'h40, 1, 0); check(status == 6'h30 && got[7:0] == model[8'h40], "SCL back");
        // a device hung in the middle of a byte
        stuck = 9; #20000 run(0, 7'h68, 8'h40, 1, 0); check(status == 6'h18, "SDA held");
        run(2, 0, 0, 0, 0); check(status == 6'h30 && stuck == 0, "freed");
        run(0, 7'h68, 8'h40, 1, 0); check(status == 6'h30 && got[7:0] == model[8'h40], "after freeing");
        $display("%0d checks, %0d faults", checks, errors);
        $display("RESULT: %0s", errors || checks < 25 + ROUNDS ? "FAIL" : "PASS"); $finish;
    end
    initial begin #900_000_000 $display("watchdog"); $display("RESULT: FAIL"); $finish; end
endmodule
