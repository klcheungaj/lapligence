`timescale 1ns / 1ps
// A concatenation target whose second member is an indexed part-select with
// a variable base: an error (IEEE 1800-2009 10.2, Table 10-1; decision
// SB-D2). See readme.md.
module tb;
  logic [3:0] w;
  logic [7:0] v;
  logic [2:0] i = 3'd1;
  logic [5:0] x = 6'h2d;
  assign {w, v[i +: 2]} = x;
  initial begin
    #1 $display("w=%h v=%b", w, v);
    $finish;
  end
endmodule
