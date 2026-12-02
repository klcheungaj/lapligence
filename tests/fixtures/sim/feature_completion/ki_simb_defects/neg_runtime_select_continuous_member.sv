`timescale 1ns / 1ps
// A continuous assignment to a member of an array element that a variable
// selects, and to a bit of a constant element: errors (IEEE 1800-2009 10.2,
// Table 10-1; decision SB-D2). The first one is reported. See readme.md.
module tb;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } p_t;
  p_t s [4];
  logic [7:0] arr [4];
  logic [1:0] i = 2'd1;
  logic [2:0] j = 3'd5;
  logic [3:0] x = 4'h6;
  assign s[i].lo = x;
  assign arr[2][j] = x[0];
  initial begin
    #1 $display("s1=%h arr2=%b", s[1], arr[2]);
    $finish;
  end
endmodule
