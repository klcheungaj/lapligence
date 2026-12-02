`timescale 1ns / 1ps
// The always_comb write of `cv[i][3:0]` writes the longest static prefix `cv`
// (IEEE 1800-2009 11.5.3), so a continuous assignment to `cv[3][7:4]` mixes
// procedural and continuous writers of one expansion: an error (6.5).
module tb;
  logic [3:0][7:0] cv;
  logic [1:0]      i = 2'd0;
  logic [3:0]      a = 4'h5;
  logic [3:0]      b = 4'ha;

  always_comb cv[i][3:0] = a;
  assign cv[3][7:4] = b;

  initial begin
    #1 $display("cv=%h", cv);
    $finish;
  end
endmodule
