// SPDX-License-Identifier: GPL-3.0-or-later
// A pulse-width modulator: `out` is high for DUTY of every PERIOD clocks. Used to validate
// mixed runs with an RC filter that averages the output.
module pwm_gen #(
    parameter PERIOD = 16,
    parameter DUTY   = 4
) (
    input  wire clk,
    output reg  out
);
  reg [7:0] count;

  initial begin
    count = 8'd0;
    out   = 1'b0;
  end

  always @(posedge clk) begin
    if (count == PERIOD - 1) count <= 8'd0;
    else count <= count + 8'd1;
    out <= (count < DUTY - 1) || (count == PERIOD - 1);
  end
endmodule
