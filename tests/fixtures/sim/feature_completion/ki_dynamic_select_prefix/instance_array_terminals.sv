`timescale 1ns / 1ps
// An instance-array terminal that is a select below a runtime selector
// (e[k +: 2], pv[j][1:0]) drives each instance from the bits that selector
// names, so every bit of its enclosing prefix wakes the terminal (IEEE
// 1800-2009 11.5.3, 23.3.3.5). Expected output and clause quotes: readme.md.
module xor2 (
    output y,
    input  a,
    input  b
);
  assign y = a ^ b;
endmodule

module tb;
  logic [8:1]      e = '0;
  logic [3:0][3:0] pv = '0;
  int              k = 5;
  logic [1:0]      j = 2'd2;
  wire  [1:0]      w;
  wire  [1:0]      x;

  xor2 ue[1:0] (w, e[k+:2], 2'b00);
  xor2 up[1:0] (x, pv[j][1:0], 2'b11);

  // Each step changes one bit or element while the selectors hold.
  initial begin
    #1 $display("t1 k=%0d j=%0d w=%b x=%b", k, j, w, x);
    e[5] = 1'b1;
    #1 $display("t2 w=%b x=%b", w, x);
    e[6] = 1'b1;
    #1 $display("t3 w=%b x=%b", w, x);
    pv[2] = 4'b0001;
    #1 $display("t4 w=%b x=%b", w, x);
    pv[0] = 4'b1111;
    #1 $display("t5 w=%b x=%b", w, x);
    $finish;
  end
endmodule
