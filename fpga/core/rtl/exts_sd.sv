// SPDX-License-Identifier: GPL-3.0-or-later
// The SD card host (sd_host.v) on the AE350's EXTS bus.
//
// Its registers are words 0 to 13 of the slave's window. Anything but an
// aligned word there gets an AHB ERROR response. A transfer takes two wait
// states, which is also the spacing sd_host's DATA register needs.
`default_nettype none
module exts_sd (
    input  wire        clk,
    input  wire        resetn,
    input  wire [31:0] haddr,
    input  wire [1:0]  htrans,
    input  wire        hsel,
    input  wire        hwrite,
    input  wire [2:0]  hsize,
    input  wire [31:0] hwdata,
    input  wire        hready_in,
    output reg  [31:0] hrdata,
    output reg         hready,
    output reg         hresp,
    output wire        sd_clk,
    output wire        cmd_o,
    output wire        cmd_oe,
    input  wire        cmd_i,
    output wire [3:0]  dat_o,
    output wire        dat_oe,
    input  wire [3:0]  dat_i,
    input  wire        detect
);
    reg [3:0]  index;
    reg        write, bad, first, second, error;
    wire [31:0] rdata;

    always @(posedge clk) begin
        first <= 1'b0;
        second <= first && !bad;
        error <= first && bad;
        if (hready) begin
            hresp <= 1'b0;
            if (hready_in && hsel && htrans[1]) begin
                index <= haddr[5:2];
                write <= hwrite;
                bad <= haddr[14:6] != 9'd0 || haddr[5:2] > 4'd13 || haddr[1:0] != 2'd0 ||
                       hsize != 3'd2;
                first <= 1'b1;
                hready <= 1'b0;
            end
        end
        if (first && bad) hresp <= 1'b1;
        if (second) hrdata <= rdata;
        if (second || error) hready <= 1'b1;
        if (!resetn) begin
            first <= 1'b0;
            second <= 1'b0;
            error <= 1'b0;
            hready <= 1'b1;
            hresp <= 1'b0;
        end
    end

    sd_host host (
        .clk(clk), .rst(!resetn),
        .strobe(first && !bad), .write(write), .addr(index), .wdata(hwdata), .rdata(rdata),
        .sd_clk(sd_clk), .cmd_o(cmd_o), .cmd_oe(cmd_oe), .cmd_i(cmd_i),
        .dat_o(dat_o), .dat_oe(dat_oe), .dat_i(dat_i), .detect(detect));
    wire unused = &{1'b0, haddr[31:15], htrans[0]};
endmodule
`default_nettype wire
