// SPDX-License-Identifier: GPL-3.0-or-later
// The SD host's buffer: 16 blocks, one port. In its own file, so that a gate-level bench can keep this model.
`default_nettype none
`ifdef BUFFER_STUB
(* blackbox *)
`endif
module sd_buffer (
    input  wire        clk,
    input  wire        we,
    input  wire [10:0] addr,
    input  wire [31:0] d,
    output reg  [31:0] q
);
`ifndef BUFFER_STUB
    reg [31:0] mem [0:2047];
    always @(posedge clk) if (we) mem[addr] <= d; else q <= mem[addr];
`endif
endmodule
`default_nettype wire
