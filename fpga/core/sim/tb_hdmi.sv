// SPDX-License-Identifier: GPL-3.0-only
// The HDMI transmitter with sound: its raster is checked, every word it hands
// the serialiser goes into a hash for hdmi.sh to compare between versions, and
// the samples a packet takes must not have moved at the edge that takes them.
`timescale 1ns/1ps
module tb_hdmi;
    logic clk = 0; always #5 clk = ~clk;
    logic reset = 1, aud = 0, moved_w = 0, moved_b = 0, was_en = 0;
    logic [23:0] rgb = 0; logic [15:0] l = 1, r = 2;
    wire [10:0] cx; wire [9:0] cy;
    hdmi_silent dut (.clk_pixel(clk), .clk_pixel_x5(1'b0), .clk_audio(aud), .audio_left(l), .audio_right(r),
        .audio_rate_48k(1'b1), .reset(reset),
`ifndef OLD
        .reset_full(reset),
`endif
        .rgb(rgb), .tmds(), .tmds_clock(), .cx(cx), .cy(cy));
`define P dut.transmitter.true_hdmi_output.packet_picker
    logic [63:0] hash = 64'hcbf29ce484222325;
    integer t = 0, bad = 0, takes = 0, fills = 0; logic [10:0] px = 0; logic [9:0] py = 0;
    logic [191:0] half [1:0], half0 [1:0], word, word0; logic [31:0] xfer, xfer0; logic cur0 = 0;
    always_comb begin
        for (int i = 0; i < 4; i++) for (int c = 0; c < 2; c++) begin
            half[0][48*i+24*c +: 24] = `P.audio_sample_word_buffer[0][i][c];
            half[1][48*i+24*c +: 24] = `P.audio_sample_word_buffer[1][i][c];
            word[48*i+24*c +: 24] = `P.audio_sample_word_packet[i][c];
        end
        xfer = {`P.audio_sample_word_transfer[1], `P.audio_sample_word_transfer[0]};
    end
    always @(posedge clk) begin         // the values before this edge
        half0 <= half; word0 <= word; xfer0 <= xfer; cur0 <= `P.sample_buffer_current;
        if (!reset) begin
            t <= t + 1; px <= cx; py <= cy;
            if (t > 1 && !(cx == (px == 1649 ? 0 : px + 1) && cy == (px == 1649 ? (py == 749 ? 0 : py + 1) : py))) bad <= bad + 1;
            hash <= (hash ^ {dut.transmitter.tmds_internal[2], dut.transmitter.tmds_internal[1], dut.transmitter.tmds_internal[0]}) * 64'h100000001b3;
        end
        rgb <= {rgb[22:0], rgb[23] ^ rgb[22] ^ rgb[17] ^ rgb[0] ^ 1'b1};
        aud <= (t % 1521) == 7;         // 48.8 kHz at 74.25 MHz
        if ((t % 1521) == 6) begin l <= l * 5 + 3; r <= r * 13 + 7; end
    end
    // Just after an edge: did what was taken at it move at it?
    always @(negedge clk) if (t > 10) begin
        if (word != word0) begin
            takes = takes + 1;
            if (word != half0[!cur0]) bad = bad + 1;            // the half it should be
            if (half[!cur0] != half0[!cur0] || `P.sample_buffer_current != cur0) moved_w = 1;
        end
        if (half[0] != half0[0] || half[1] != half0[1]) begin
            fills = fills + 1;
            if (xfer != xfer0) moved_b = 1;
        end
    end
    initial begin
        repeat (6) @(posedge clk); #1 reset = 0;
        repeat (2 * 1650 * 750 + 5000) @(posedge clk);
        $display("hash %h, %0d words filled, %0d packets taken, raster faults %0d, moved %b %b", hash, fills, takes, bad, moved_w, moved_b);
        $display("RESULT: %0s", bad == 0 && takes > 300 && fills > 1200 && !moved_w && !moved_b ? "PASS" : "FAIL");
        $finish;
    end
endmodule
