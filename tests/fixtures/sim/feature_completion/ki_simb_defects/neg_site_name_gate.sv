`timescale 1ns / 1ps
// An unnamed gate and an always_comb process both write variable `g`: an
// error (IEEE 1800-2009 9.2.2.2, 10.3.2) that names the gate by its kind and
// scope. See readme.md.
module tb;
  logic g;
  logic x = 1'b1;
  logic y = 1'b0;
  and (g, x, y);
  always_comb g = x;
  initial begin
    #1 $display("%b", g);
    $finish;
  end
endmodule
