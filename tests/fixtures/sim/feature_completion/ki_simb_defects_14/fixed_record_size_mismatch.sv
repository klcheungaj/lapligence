// A queue of records whose size differs from the fixed array it is assigned
// to stops the run (SV 7.6); the array keeps its elements.
`timescale 1ns/1ns
module tb;
  typedef struct { int q[$]; int v; } e_t;
  e_t earr[2];
  e_t eq[$];
  e_t one;
  initial begin
    one.v = 1;
    repeat (3) eq.push_back(one);
    earr[1].v = 5;
    $display("before %0d", earr[1].v);
    earr = eq;
    $display("after %0d", earr[1].v);
  end
endmodule
