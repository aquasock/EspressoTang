// SPDX-License-Identifier: GPL-3.0-only
// The board's status LED: red on the FPGA's READY pin, blue on DONE, green on V13.
// Each colour is on for LEVEL / 255 of a cycle of 255 steps, about 590 a second.
//
// Registers, 32-bit accesses only, anything else gets an ERROR response:
//   0x0  ID, read: ID_VALUE.
//   0x4  COLOUR, read and write: 0x00RRGGBB. White after a reset, as the LED is
//        while the FPGA has its pins to itself. Taken at a cycle's start.
//
// The slave side is ahb_relay's: hsel lasts one clock, hwdata is there in the next.
`default_nettype none
module exts_led #(
    parameter [31:0]  ID_VALUE = 32'h4c454431,  // "LED1"
    parameter integer STEP = 500                // clocks
) (
    input  wire        clk,
    input  wire        resetn,
    input  wire [11:0] haddr,
    input  wire        hsel,
    input  wire        hwrite,
    input  wire [2:0]  hsize,
    input  wire [31:0] hwdata,
    output reg  [31:0] hrdata = 32'd0,
    output reg         hready = 1'b1,
    output reg         hresp = 1'b0,
    output reg  [2:0]  on = 3'b111,             // red, green, blue
    output reg         drive = 1'b0             // after a reset the pins are let go for a clock
);
    reg [23:0] colour = 24'hffffff, shown = 24'hffffff;
    reg [8:0]  count = 9'd0;
    reg [7:0]  step = 8'd0;                     // 0 to 254
    reg        act = 1'b0;
    wire       bad = haddr[9:3] != 7'd0 || haddr[1:0] != 2'd0 || hsize != 3'd2 || (hwrite && !haddr[2]);

    always @(posedge clk) begin
        act <= hsel && hwrite && !bad;
        hready <= !(hsel && bad);
        hresp <= hsel && bad;
        hrdata <= haddr[2] ? {8'd0, colour} : ID_VALUE;
        if (act) colour <= hwdata[23:0];

        count <= count == STEP - 1 ? 9'd0 : count + 1'b1;
        if (count == STEP - 1) begin
            step <= step == 8'd254 ? 8'd0 : step + 1'b1;
`ifdef MUTANT_TEAR
            shown <= colour;
`else
            if (step == 8'd254) shown <= colour;
`endif
        end
`ifdef MUTANT_FULL
        on <= {step + 1'b1 < shown[23:16], step + 1'b1 < shown[15:8], step + 1'b1 < shown[7:0]};
`else
        on <= {step < shown[23:16], step < shown[15:8], step < shown[7:0]};
`endif
        drive <= 1'b1;

        if (!resetn) begin
            colour <= 24'hffffff;
            shown <= 24'hffffff;
            act <= 1'b0;
            hready <= 1'b1;
            hresp <= 1'b0;
            on <= 3'b111;
            drive <= 1'b0;
        end
    end
endmodule
`default_nettype wire
