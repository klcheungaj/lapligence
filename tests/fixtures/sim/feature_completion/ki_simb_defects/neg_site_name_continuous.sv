`timescale 1ns / 1ps
// Two continuous assignments in instance `u` drive bits 3:2 of variable `v`:
// an error (IEEE 1800-2009 6.5) that names the other writer by its kind and
// scope, as it has no name of its own. See readme.md.
module child (input logic [3:0] a, input logic [3:0] b);
  logic [7:0] v;
  assign v[3:0] = a;
  assign v[5:2] = b;
endmodule
module tb;
  logic [3:0] a = 4'h1;
  logic [3:0] b = 4'h2;
  child u (a, b);
  initial begin
    #1 $display("%h", u.v);
    $finish;
  end
endmodule
