`timescale 1ns / 1ps
// Signals read only by port connections: the selector of an instance-array
// terminal (each instance takes its part of `e[k +: 2]`, IEEE 1800-2009
// 23.3.3.5), the selector of a single instance's terminal and the operands
// of an expression actual (23.3.3). Each is read, so lint reports none of
// them as unused. See readme.md.
module buf1 (output y, input a);
  assign y = a;
endmodule
module tb;
  logic [7:0] e = 8'b1010_0110;
  logic [2:0] k = 3'd1;
  logic [2:0] j = 3'd2;
  logic       p = 1'b1;
  logic       q = 1'b1;
  wire  [1:0] w;
  wire        w1;
  wire        w3;

  buf1 u[1:0] (w, e[k +: 2]);
  buf1 g (w1, e[j]);
  buf1 z (w3, p & q);

  initial begin
    #1 $display("%b %b %b", w, w1, w3);
    $finish;
  end
endmodule
