// SPDX-License-Identifier: GPL-3.0-or-later
// A little of everything a drawing has to show.
module parts #(parameter W = 4) (
    input  wire         clk,
    input  wire         rst_n,
    input  wire         en,
    input  wire         load,
    input  wire [W-1:0] d,
    output reg  [W-1:0] count,
    output wire [W-1:0] mixed,
    output wire         top_bit,
    output reg          seen
);
  wire [W-1:0] next = load ? d : count + 1'b1;
  always @(posedge clk or negedge rst_n)
    if (!rst_n) count <= 0;
    else if (en) count <= next;
  initial seen = 1'b0;
  always @(posedge clk) if (&count) seen <= 1'b1;
  assign mixed = {2'b10, d[0], count[W-1] ^ d[1]};
  assign top_bit = count[W-1];
endmodule
