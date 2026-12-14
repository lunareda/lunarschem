// SPDX-License-Identifier: GPL-3.0-or-later
// Testbench for counter.v: ten clock edges after reset, then stop.
`timescale 1ns / 1ps
module tb_counter;
  reg clk = 1'b0;
  reg rst = 1'b1;
  reg en = 1'b1;
  wire [3:0] q;

  counter #(.WIDTH(4)) dut (.clk(clk), .rst(rst), .en(en), .q(q));

  always #5 clk = ~clk;

  initial begin
    $dumpfile("tb_counter.vcd");
    $dumpvars(0, tb_counter);
    #12 rst = 1'b0;
    #100 $display("q=%0d", q);
    $finish;
  end
endmodule
