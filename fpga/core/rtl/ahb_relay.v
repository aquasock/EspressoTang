// SPDX-License-Identifier: GPL-3.0-only
// A register stage in front of an AHB slave that takes each transfer when it
// is offered, for the bus clock's sake: the processor's address and select
// cross the chip, and the slave's own decoding after them did not fit the
// same clock.  Here they end at flip-flops.  A transfer takes three wait
// states, and an ERROR response from the slave takes the usual two clocks
// after them.
//
// The slave must have HREADY high whenever it is not answering a transfer, as
// i2s_out does; its HREADYIN is its own HREADY.
`default_nettype none
module ahb_relay (
    input  wire        clk,
    input  wire        resetn,
    // the bus
    input  wire [11:0] haddr,
    input  wire [1:0]  htrans,
    input  wire        hsel,
    input  wire        hwrite,
    input  wire [2:0]  hsize,
    input  wire [31:0] hwdata,
    input  wire        hready_in,
    output reg  [31:0] hrdata = 32'd0,
    output reg         hready = 1'b1,
    output reg         hresp = 1'b0,
    // the slave
    output reg  [11:0] s_haddr = 12'd0,
    output wire        s_hsel,
    output reg         s_hwrite = 1'b0,
    output reg  [2:0]  s_hsize = 3'd0,
    output reg  [31:0] s_hwdata = 32'd0,
    input  wire [31:0] s_hrdata,
    input  wire        s_hready,
    input  wire        s_hresp
);
    localparam [1:0] IDLE = 2'd0,       // waiting; also the bus's last data clock
                     ADDR = 2'd1,       // the slave's address phase
                     DATA = 2'd2,       // its data phase
                     FAIL = 2'd3;       // the first clock of an ERROR response
    reg [1:0] state = IDLE;
    assign s_hsel = state == ADDR;

    always @(posedge clk) begin
        s_hwdata <= hwdata;             // steady from ADDR until the transfer ends
        if (state == IDLE) begin
            s_haddr <= haddr;
            s_hwrite <= hwrite;
            s_hsize <= hsize;
        end
        if (state == DATA)
            hrdata <= s_hrdata;
        if (!resetn) begin
            state <= IDLE;
            hready <= 1'b1;
            hresp <= 1'b0;
        end else case (state)
            IDLE: begin
                hresp <= 1'b0;
`ifdef MUTANT_READY
                if (hsel && htrans[1]) begin
`else
                if (hready_in && hsel && htrans[1]) begin
`endif
                    hready <= 1'b0;
                    state <= ADDR;
                end
            end
            ADDR: state <= DATA;
            DATA: if (s_hready) begin
                hready <= 1'b1;
                state <= IDLE;
            end else if (s_hresp) begin
`ifndef MUTANT_RESP
                hresp <= 1'b1;
`endif
                state <= FAIL;
            end
            FAIL: begin
                hready <= 1'b1;
                state <= IDLE;
            end
        endcase
    end
endmodule
`default_nettype wire
