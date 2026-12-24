// SPDX-License-Identifier: GPL-3.0-or-later
// Can the FPGA read the SD card? sd_relay on the board, at 2 Mbaud.
`default_nettype none
module top (
    input  wire       sys_clk,
    input  wire       uart_rx,
    output wire       uart_tx,
    output wire       sd_clk,
    inout  wire       sd_cmd,
    input  wire [3:0] sd_dat,
    input  wire       sd_detect
);
    reg [16:0] por_count = 17'd0;
    wire rst = ~por_count[16];
    always @(posedge sys_clk) if (rst) por_count <= por_count + 17'd1;

    wire rx_valid, tx_valid, tx_ready, cmd_out, cmd_oe;
    wire [7:0] rx_byte, tx_byte;
    assign sd_cmd = cmd_oe ? cmd_out : 1'bz;
    uart #(.DIV(25)) link (
        .clk(sys_clk), .rst(rst), .rx(uart_rx), .tx(uart_tx),
        .rx_valid(rx_valid), .rx_byte(rx_byte),
        .tx_valid(tx_valid), .tx_byte(tx_byte), .tx_ready(tx_ready));
    sd_relay relay (
        .clk(sys_clk), .rst(rst), .rx_valid(rx_valid), .rx_byte(rx_byte),
        .tx_valid(tx_valid), .tx_byte(tx_byte), .tx_ready(tx_ready),
        .sd_clk(sd_clk), .cmd_out(cmd_out), .cmd_oe(cmd_oe), .cmd_in(sd_cmd),
        .dat_in(sd_dat), .detect(sd_detect));
endmodule
`default_nettype wire
