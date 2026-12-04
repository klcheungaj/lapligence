// Constant system functions ($clog2, $bits, $size, $left, $right, $high,
// $countones, $rtoi) in variable initializers, net declaration
// assignments, continuous assignments with constant right-hand sides and a
// process's automatic initializer; and a user function with a $display in
// the same positions. A variable initializer and a net declaration
// assignment are no constant contexts (IEEE 1800-2009 6.8, 10.3.1): the
// function runs, and prints, when the initializer or the driver is
// evaluated. See readme.md.
`timescale 1ns/1ps
module tb;
  parameter int W = 20;
  typedef logic [11:0] t_t;
  t_t t = '0;
  logic [3:0] arr [5] = '{default: 4'h0};
  function automatic int noisy(int v);
    $display("noisy(%0d) called", v);
    return v + 1;
  endfunction
  logic [7:0] x = $clog2(W);
  logic [7:0] x2 = $bits(t);
  logic [7:0] x3 = $size(arr);
  logic [7:0] x4 = $left(arr) + $right(t);
  logic [7:0] x5 = $countones(8'hF3);
  logic [7:0] x6 = $rtoi(3.7);
  logic [7:0] x7 = noisy(3);
  int iv = $clog2(W) * 2;
  int iv2 = noisy(4);
  real rv = $rtoi(2.9) + 0.5;
  wire [3:0] w = $clog2(16);
  wire [7:0] w2;
  wire [7:0] w3 = noisy(5);
  logic [7:0] y;
  logic [7:0] y2;
  assign w2 = $bits(t);
  assign y = $countones(W) + $size(arr, 1);
  assign y2 = noisy(6);
  initial begin
    automatic logic [7:0] a = $clog2(W) + $bits(t_t) + $high(arr);
    #1;
    $display("x=%0d %0d %0d %0d %0d %0d %0d", x, x2, x3, x4, x5, x6, x7);
    $display("iv=%0d %0d rv=%f", iv, iv2, rv);
    $display("w=%0d %0d %0d y=%0d %0d a=%0d", w, w2, w3, y, y2, a);
    $finish;
  end
endmodule
