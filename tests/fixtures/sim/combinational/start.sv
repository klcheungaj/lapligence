// Time 0 (decisions T0-D2 and T1-D15): until every process has started, a
// continuous assignment or always_comb that a start woke waits behind the
// starts still queued. The initial procedure declared after the one that
// writes `a` and `b` therefore reads the outputs as they were; a #0 and a
// later time read the new ones. See readme.md.
`timescale 1ns/1ns
module tb;
  logic a, b;
  wire y;
  assign y = ~a;  // a plain copy is read at its source (T1-D20)
  logic z;
  always_comb z = b;
  initial begin
    a = 1'b1;
    b = 1'b1;
  end
  initial $display("start y=%b z=%b", y, z);
  initial #0 $display("zero y=%b z=%b", y, z);
  initial #1 $display("one y=%b z=%b", y, z);
  initial #2 $finish;
endmodule
