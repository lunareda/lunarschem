// SPDX-License-Identifier: GPL-3.0-or-later
// Control logic of a successive approximation ADC, used to validate mixed runs.
// `comp` is high while the analog input is above the DAC output. After `start`, one bit is
// decided per clock, most significant first, and `done` goes high with the final code.
module sar_ctrl #(
    parameter BITS = 6
) (
    input  wire            clk,
    input  wire            start,
    input  wire            comp,
    output reg             done,
    output reg  [BITS-1:0] code
);
  reg [BITS-1:0] trial;
  reg busy;

  initial begin
    done  = 1'b0;
    busy  = 1'b0;
    code  = {BITS{1'b0}};
    trial = {BITS{1'b0}};
  end

  always @(posedge clk) begin
    if (!busy) begin
      if (start && !done) begin
        busy  <= 1'b1;
        trial <= {1'b1, {(BITS - 1) {1'b0}}};
        code  <= {1'b1, {(BITS - 1) {1'b0}}};
      end
    end else begin
      code  <= (comp ? code : (code & ~trial)) | (trial >> 1);
      trial <= trial >> 1;
      if (trial == {{(BITS - 1) {1'b0}}, 1'b1}) begin
        busy <= 1'b0;
        done <= 1'b1;
      end
    end
  end
endmodule
