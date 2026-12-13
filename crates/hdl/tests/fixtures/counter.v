// SPDX-License-Identifier: GPL-3.0-or-later
// A small synchronous counter used as a test design for digital simulation.
module counter #(
    parameter WIDTH = 4
) (
    input  wire             clk,
    input  wire             rst,
    input  wire             en,
    output reg  [WIDTH-1:0] q
);
  always @(posedge clk) begin
    if (rst) q <= {WIDTH{1'b0}};
    else if (en) q <= q + 1'b1;
  end
endmodule
