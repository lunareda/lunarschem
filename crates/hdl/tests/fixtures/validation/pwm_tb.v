// SPDX-License-Identifier: GPL-3.0-or-later
// Testbench for pwm_gen: the same 10 MHz clock the mixed run uses, for 80 us. Used to check the
// one-way route, which replays the block's recorded output into the analog filter.
`timescale 1ns / 1ps
module pwm_tb;
  reg clk = 1'b0;
  wire out;

  pwm_gen dut (
      .clk(clk),
      .out(out)
  );

  initial begin
    #50;
    forever begin
      clk = 1'b1;
      #50;
      clk = 1'b0;
      #50;
    end
  end

  initial begin
    #80000 $finish;
  end
endmodule
