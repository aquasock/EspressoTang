// SPDX-License-Identifier: GPL-3.0-or-later
// 8N1 UART, clk / DIV baud.
`default_nettype none
module uart #(parameter integer DIV = 25) (
    input  wire       clk,
    input  wire       rst,
    input  wire       rx,
    output wire       tx,
    output reg        rx_valid,
    output reg  [7:0] rx_byte,
    input  wire       tx_valid,
    input  wire [7:0] tx_byte,
    output wire       tx_ready
);
    reg [1:0] sync;
    reg [7:0] rx_count, tx_count;
    reg [3:0] rx_bit, tx_bit;
    reg       rx_busy;
    reg [9:0] tx_shift;
    assign tx = tx_shift[0];
    assign tx_ready = tx_bit == 4'd0;
    always @(posedge clk) begin
        rx_valid <= 1'b0;
        sync <= {sync[0], rx};
        if (rst) begin
            sync <= 2'b11;
            rx_busy <= 1'b0;
            tx_bit <= 4'd0;
            tx_shift <= 10'h3ff;
        end else begin
            if (!rx_busy) begin
                rx_count <= DIV[7:0] / 8'd2;
                rx_bit <= 4'd0;
                rx_busy <= !sync[1];
            end else if (rx_count != 8'd0) rx_count <= rx_count - 8'd1;
            else begin
                rx_count <= DIV[7:0] - 8'd1;
                rx_bit <= rx_bit + 4'd1;
                if (rx_bit == 4'd0) rx_busy <= !sync[1];
                else if (rx_bit == 4'd9) begin
                    rx_busy <= 1'b0;
                    rx_valid <= sync[1];
                end else rx_byte <= {sync[1], rx_byte[7:1]};
            end
            if (tx_bit == 4'd0) begin
                tx_count <= DIV[7:0] - 8'd1;
                if (tx_valid) begin
                    tx_shift <= {1'b1, tx_byte, 1'b0};
                    tx_bit <= 4'd10;
                end
            end else if (tx_count != 8'd0) tx_count <= tx_count - 8'd1;
            else begin
                tx_count <= DIV[7:0] - 8'd1;
                tx_shift <= {1'b1, tx_shift[9:1]};
                tx_bit <= tx_bit - 4'd1;
            end
        end
    end
endmodule
`default_nettype wire
