`timescale 1ns / 1ps
// A continuous assignment to a bit of a variable that a variable selects: an
// error, as a continuous assignment drives only constant bit-selects and
// part-selects of a variable (IEEE 1800-2009 10.2, Table 10-1; decision
// SB-D2). See readme.md.
module tb;
  logic [7:0] v;
  logic [2:0] i = 3'd2;
  logic x = 1'b1;
  assign v[i] = x;
  initial begin
    #1 $display("v=%b", v);
    $finish;
  end
endmodule
