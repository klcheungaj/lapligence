`timescale 1ns/1ns
// simb-cells: VPI value-change callbacks on an array cell and on variables
// written in one turn run in the order of the writes, also when a process
// waits on another cell of the array by name (late_vpi.c).
module tb;
  logic [7:0] xs [0:3];
  logic [7:0] v, w;
  int n1;
  // A wait on xs[1] by name: the waiters of xs's cells wake after the
  // waiters of other storage, but its callbacks keep their place.
  always @(xs[1]) n1 = n1 + 1;
  initial begin
    xs[0] = 0; xs[1] = 0; xs[2] = 0; xs[3] = 0; v = 0; w = 0;
    #5 xs[2] = 1; v = 1; w = 1;
    #5 xs[2] = 2; w = 2;
    #5 $finish;
  end
endmodule
