`timescale 1ns/1ns
// simb-cells: a reader of an array at a run-time index wakes when the selected
// cell changes, even when a cell written before it in the same turn ends at
// its old value.
module tb;
  logic [7:0] xs [0:3];
  logic [7:0] seen0;
  int i = 1;
  int one, any;
  // The waits on xs[0] and xs[1] name the cells; nothing prints the first.
  always @(xs[0]) seen0 = xs[0];
  always @(xs[1]) one = one + 1;
  always @(xs[i]) any = any + 1;
  initial begin
    xs[0] = 0; xs[1] = 0; xs[2] = 0; xs[3] = 0;
    #1 one = 0; any = 0;
    #1 xs[0] = 1;
    xs[0] = 0;
    xs[1] = 5;
    #1 $display("one=%0d any=%0d", one, any);
    $finish;
  end
endmodule
