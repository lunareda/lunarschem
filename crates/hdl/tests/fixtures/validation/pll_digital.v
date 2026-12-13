// SPDX-License-Identifier: GPL-3.0-or-later
// The digital half of a charge-pump PLL: a divide-by-N counter on the oscillator and a
// phase-frequency detector comparing it with the reference. Used to validate mixed runs in a
// feedback loop that must lock.
module pll_digital #(
    parameter N = 8
) (
    input  wire refclk,
    input  wire vco,
    output reg  up,
    output reg  dn,
    output reg  fb
);
  reg [7:0] count;
  wire clear = up & dn;

  initial begin
    count = 8'd0;
    fb    = 1'b0;
    up    = 1'b0;
    dn    = 1'b0;
  end

  always @(posedge vco) begin
    if (count == N / 2 - 1) begin
      count <= 8'd0;
      fb    <= ~fb;
    end else begin
      count <= count + 8'd1;
    end
  end

  always @(posedge refclk or posedge clear) begin
    if (clear) up <= 1'b0;
    else up <= 1'b1;
  end

  always @(posedge fb or posedge clear) begin
    if (clear) dn <= 1'b0;
    else dn <= 1'b1;
  end
endmodule
