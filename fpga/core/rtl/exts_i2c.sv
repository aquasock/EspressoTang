// SPDX-License-Identifier: GPL-3.0-only
// The I2C bus on the dock's USB-A port, for the clock and the Wii adapter. The
// core is its only master. The rules are TinyTang's (fpga/desktop/i2c_master.sv):
//   - SCL is read back. After letting it go the engine waits until it is high,
//     so a device may stretch the clock, for STRETCH clocks at the most.
//   - A read writes the register's number, sends STOP, pauses, and reads in a
//     transfer of its own. A Wii controller sends only ff after a repeated START
//     or without the pause; the DS3231 keeps its register across the STOP.
//
// Registers, 32-bit accesses only, anything else gets an ERROR response:
//   0x0  ID, read: ID_VALUE.
//   0x4  COMMAND, write; ignored while busy. Bits 6:0 the device, 15:8 the
//        register, 19:16 the bytes, 25:24 what to do:
//          0  read 1 to 8 bytes
//          1  write 0 to 8 bytes after the register's number
//          2  free the bus: nine clocks with SDA let go, then STOP
//   0x8  STATUS, read. Of the last command: bit 0 busy, bit 1 a byte was not
//        acknowledged, bit 2 SCL was held low too long, bit 3 SDA was low before
//        the START. Of now: bit 4 SCL's level, bit 5 SDA's.
//   0xc  DATA, bytes 0 to 3; 0x10  DATA, bytes 4 to 7. The first byte is the
//        lowest. Written before a write; it is used up. After a read of n bytes
//        they are the highest n of the eight. Not to be written while busy.
//
// The slave side is ahb_relay's: hsel lasts one clock, hwdata is there in the next.
`default_nettype none
module exts_i2c #(
    parameter [31:0]  ID_VALUE = 32'h49324331,  // "I2C1"
    parameter integer QUARTER = 188,            // clocks in a quarter of a bit: 99.7 kHz at 75 MHz
    parameter integer STRETCH = 75_000,         // 1 ms
    parameter integer PAUSE = 80                // quarters between a read's two parts, 200 us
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
    // open drain: 1 pulls the line low
    output reg         scl_low = 1'b0,
    output reg         sda_low = 1'b0,
    input  wire        scl_in,
    input  wire        sda_in
);
    // The lines, each believed when four samples agree.
    reg [4:0] scl_s = 5'h1f, sda_s = 5'h1f;
    reg scl = 1'b1, sda = 1'b1;
    always @(posedge clk) begin
        scl_s <= {scl_s[3:0], scl_in};
        sda_s <= {sda_s[3:0], sda_in};
`ifdef MUTANT_NEEDLE
        {scl, sda} <= {scl_s[1], sda_s[1]};
`else
        if (scl_s[4:1] == 4'hf) scl <= 1'b1; else if (scl_s[4:1] == 4'h0) scl <= 1'b0;
        if (sda_s[4:1] == 4'hf) sda <= 1'b1; else if (sda_s[4:1] == 4'h0) sda <= 1'b0;
`endif
    end

    localparam [2:0] IDLE = 3'd0, START = 3'd1, BYTE = 3'd2, STOP = 3'd3, REST = 3'd4;
    // which byte is on the bus
    localparam [2:0] DEVICE = 3'd0, NUMBER = 3'd1, OUT = 3'd2, AGAIN = 3'd3, IN = 3'd4, FREE = 3'd5;
    reg [2:0]  state = IDLE, step = DEVICE;
    reg [1:0]  phase = 2'd0;
    reg [3:0]  bits = 4'd0;
    reg [8:0]  shift = 9'd0;                    // a byte and its acknowledgement
    reg [63:0] data = 64'd0;
    reg [6:0]  device = 7'd0;
    reg [7:0]  number = 8'd0;
    reg [3:0]  left = 4'd0;
    reg        reading = 1'b0, again = 1'b0;    // again: this STOP is a read's first
    reg        nack = 1'b0, late = 1'b0, held = 1'b0;
    reg [15:0] count = 16'd0;
    reg [16:0] stretch = 17'd0;
    reg [7:0]  rest = 8'd0;
    wire busy = state != IDLE;

`ifdef MUTANT_BLIND
    wire waiting = 1'b0;
`else
    wire waiting = busy && !scl_low && !scl;
`endif
    wire tick = count == QUARTER - 1;

    // the bus's side
    reg        act = 1'b0;                      // a write's data is here
    reg [2:0]  index = 3'd0;
    wire       bad = haddr[10:5] != 6'd0 || haddr[4:2] > 3'd4 || haddr[1:0] != 2'd0 ||
                     hsize != 3'd2 || (hwrite ? haddr[4:2] == 3'd0 || haddr[4:2] == 3'd2 : haddr[4:2] == 3'd1);

    always @(posedge clk) begin
        act <= hsel && hwrite && !bad;
        index <= haddr[4:2];
        hready <= !(hsel && bad);
        hresp <= hsel && bad;
        case (haddr[4:2])
            3'd0: hrdata <= ID_VALUE;
            3'd2: hrdata <= {26'd0, sda, scl, held, late, nack, busy};
            3'd3: hrdata <= data[31:0];
            default: hrdata <= data[63:32];
        endcase

        count <= (!busy || waiting || tick) ? 16'd0 : count + 1'b1;
        stretch <= waiting ? stretch + 1'b1 : 17'd0;

        if (act && index == 3'd3) data[31:0] <= hwdata;
        if (act && index == 3'd4) data[63:32] <= hwdata;
        if (act && index == 3'd1 && !busy) begin
            device <= hwdata[6:0];
            number <= hwdata[15:8];
            left <= hwdata[19:16];
            reading <= hwdata[25:24] == 2'd0;
            again <= 1'b0;
            {held, late, nack} <= 3'd0;
            phase <= 2'd0;
            bits <= 4'd8;
            step <= hwdata[25] ? FREE : DEVICE;
            shift <= hwdata[25] ? 9'h1ff : {hwdata[6:0], 1'b0, 1'b1};
            state <= hwdata[25] ? BYTE : START;
        end else if (stretch == STRETCH) begin
            // No STOP can be sent on a clock line that is held.
            late <= 1'b1;
            scl_low <= 1'b0;
            sda_low <= 1'b0;
            state <= IDLE;
        end else if (tick) begin
            phase <= phase + 1'b1;
            case (state)
                START: case (phase)
                    2'd0: ;
                    2'd1: if (!sda) begin
                        held <= 1'b1;
                        state <= IDLE;
                    end else
                        sda_low <= 1'b1;
                    2'd2: ;
                    2'd3: begin
                        scl_low <= 1'b1;
                        state <= BYTE;
                    end
                endcase
                BYTE: case (phase)
                    2'd0: sda_low <= !shift[8];
                    2'd1: scl_low <= 1'b0;
                    2'd2: shift <= {shift[7:0], sda};
                    2'd3: begin
                        scl_low <= 1'b1;
                        bits <= bits - 1'b1;
                        if (bits == 4'd0) begin
                            bits <= 4'd8;
                            state <= STOP;              // unless there is more
                            case (step)
                                DEVICE: if (shift[0]) nack <= 1'b1; else begin
                                    shift <= {number, 1'b1};
                                    step <= NUMBER;
                                    state <= BYTE;
                                end
                                NUMBER: if (shift[0]) nack <= 1'b1;
                                else if (reading) again <= 1'b1;
                                else if (left != 0) begin
                                    shift <= {data[7:0], 1'b1};
                                    step <= OUT;
                                    state <= BYTE;
                                end
                                OUT: begin
                                    data <= {8'd0, data[63:8]};
                                    left <= left - 1'b1;
                                    if (shift[0]) nack <= 1'b1;
                                    else if (left != 4'd1) begin
                                        shift <= {data[15:8], 1'b1};
                                        state <= BYTE;
                                    end
                                end
                                AGAIN: if (shift[0]) nack <= 1'b1; else begin
                                    shift <= {8'hff, left == 4'd1};
                                    step <= IN;
                                    state <= BYTE;
                                end
                                IN: begin
                                    data <= {shift[8:1], data[63:8]};
                                    left <= left - 1'b1;
                                    if (left != 4'd1) begin
`ifdef MUTANT_ACK
                                        shift <= 9'h1fe;
`else
                                        shift <= {8'hff, left == 4'd2};
`endif
                                        state <= BYTE;
                                    end
                                end
                                default: ;
                            endcase
                        end
                    end
                endcase
                STOP: case (phase)
                    2'd0: sda_low <= 1'b1;
                    2'd1: scl_low <= 1'b0;
                    2'd2: ;
                    2'd3: begin
                        sda_low <= 1'b0;
                        rest <= 8'd0;
                        state <= REST;
                    end
                endcase
                default: begin                          // REST: the bus free for a moment
                    phase <= 2'd0;
                    rest <= rest + 1'b1;
`ifdef MUTANT_PAUSE
                    if (rest == 8'd1) begin
`else
                    if (rest == (again ? PAUSE : 1)) begin
`endif
                        again <= 1'b0;
                        shift <= {device, 1'b1, 1'b1};
                        step <= AGAIN;
                        state <= again ? START : IDLE;
                    end
                end
            endcase
        end

        if (!resetn) begin
            state <= IDLE;
            scl_low <= 1'b0;
            sda_low <= 1'b0;
            act <= 1'b0;
            hready <= 1'b1;
            hresp <= 1'b0;
            {held, late, nack} <= 3'd0;
        end
    end
endmodule
`default_nettype wire
