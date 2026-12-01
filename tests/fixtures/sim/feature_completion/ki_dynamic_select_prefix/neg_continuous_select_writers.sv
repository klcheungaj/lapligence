`timescale 1ns / 1ps
// The continuous assignment to `cv[i][3:0]` writes the longest static prefix
// `cv` (IEEE 1800-2009 11.5.3), so the second continuous assignment writes a
// term of its expansion: an error (6.5). See readme.md.
module tb;
  logic [3:0][7:0] cv;
  logic [1:0]      i = 2'd0;
  logic [3:0]      a = 4'h5;
  logic [3:0]      b = 4'ha;

  assign cv[i][3:0] = a;
  assign cv[3][7:4] = b;

  initial begin
    #1 $display("cv=%h", cv);
    $finish;
  end
endmodule
