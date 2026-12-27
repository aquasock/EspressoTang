// SPDX-License-Identifier: GPL-3.0-only
// The sound for the dock's speaker: its amplifier, a MAX98357A, plays one channel,
// so it gets the mean of both, at a level of its own.
//
// It takes i2s_out's SCLK and LRCK, which go to the amplifier's pins too, and drives
// the data alone: as SCLK falls, two bus clocks later, where the amplifier samples as
// it rises, 12 later. In each channel come the I2S delay bit, 16 bits and zeros. A
// pair is heard one frame after i2s_out's.
module spk_out (
    input  wire        clk,
    input  wire        resetn,
    input  wire        sclk,
    input  wire        lrck,
    input  wire        toggle,          // flips as a pair is taken
    input  wire [15:0] left,            // which is here from the clock after on
    input  wire [15:0] right,
    input  wire [8:0]  level,           // of 256, and no more
    output reg         sdin
);
    // (left + right) * level / 512, a bit of the level a clock, the lowest first: there
    // are 1536 clocks for the ten.
    reg [1:0] seen = 2'b00;
    reg [3:0] step = 4'd15;             // 0 to 8 while it works
    reg [8:0] factor = 9'd0;
    reg signed [16:0] sum = 17'd0;
    reg signed [25:0] product = 26'd0;
    reg [15:0] mono = 16'd0;
    wire signed [17:0] top = $signed(product[25:9]) + (factor[0] ? sum : 17'sd0);

    reg sclk_q = 1'b0, lrck_q = 1'b0;
    reg [15:0] held = 16'd0, shift = 16'd0;

    always @(posedge clk) begin
        if (!resetn) begin
            seen <= 2'b00;
            step <= 4'd15;
            factor <= 9'd0;
            sum <= 17'd0;
            product <= 26'd0;
            mono <= 16'd0;
            sclk_q <= 1'b0;
            lrck_q <= 1'b0;
            held <= 16'd0;
            shift <= 16'd0;
            sdin <= 1'b0;
        end else begin
            seen <= {seen[0], toggle};
            if (seen[1] != seen[0]) begin
                sum <= $signed(left) + $signed(right);
                factor <= level;
                product <= 26'd0;
                step <= 4'd0;
            end else if (step <= 4'd8) begin
`ifdef MUTANT_SIGN
                product <= {1'b0, top[16:0], product[8:1]};
`else
                product <= {top, product[8:1]};
`endif
                factor <= {1'b0, factor[8:1]};
                step <= step + 4'd1;
            end else if (step == 4'd9) begin
                mono <= product[24:9];
                step <= 4'd15;
            end

            sclk_q <= sclk;
            if (sclk_q && !sclk) begin
                lrck_q <= lrck;
                if (lrck != lrck_q) begin
                    sdin <= 1'b0;
`ifdef MUTANT_BIT
                    shift <= {lrck ? held[14:0] : mono[14:0], 1'b0};
`else
                    shift <= lrck ? held : mono;
`endif
                    if (!lrck)
                        held <= mono;
                end else begin
                    sdin <= shift[15];
                    shift <= {shift[14:0], 1'b0};
                end
            end
        end
    end
endmodule
