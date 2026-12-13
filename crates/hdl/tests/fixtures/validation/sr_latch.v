// SPDX-License-Identifier: GPL-3.0-or-later
// The set-reset latch of a relaxation oscillator: an analog capacitor charges until `set_in`
// rises, `q` then discharges it until `reset_in` rises. Used to validate mixed runs where the
// digital output feeds back into the analog circuit.
module sr_latch (
    input  wire set_in,
    input  wire reset_in,
    output reg  q
);
  initial q = 1'b0;

  always @(posedge set_in or posedge reset_in) begin
    if (reset_in) q <= 1'b0;
    else q <= 1'b1;
  end
endmodule
