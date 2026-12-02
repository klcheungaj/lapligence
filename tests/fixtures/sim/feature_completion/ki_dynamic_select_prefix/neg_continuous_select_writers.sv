`timescale 1ns / 1ps
// The output port connected to `cv[i][3:0]` is a continuous assignment
// (IEEE 1800-2009 23.3.3.2) that writes the longest static prefix `cv`
// (11.5.3), so the continuous assignment to `cv[3][7:4]` writes a term of its
// expansion: an error (6.5). See readme.md.
module drv (output logic [3:0] y, input logic [3:0] a);
  assign y = a;
endmodule
module tb;
  logic [3:0][7:0] cv;
  logic [1:0]      i = 2'd0;
  logic [3:0]      a = 4'h5;
  logic [3:0]      b = 4'ha;

  drv d (.y(cv[i][3:0]), .a(a));
  assign cv[3][7:4] = b;

  initial begin
    #1 $display("cv=%h", cv);
    $finish;
  end
endmodule
