// Decision T1-D17: an intermediate of combinational logic that nothing but
// the logic of its own module instance reads is evaluated as part of the
// logic that reads it (a group), and a write of what the intermediate reads
// wakes the group at that write, at the group's level of the logic, as a
// write wakes the logic that reads it directly (T1-D15). Here `a` is such an
// intermediate of `r`; `x` is not, because a process waits on it. A write of
// d wakes x's assignment and r's group, in the order of the declarations of
// x and a; x's change then wakes s, behind r. So r changes before s, and so
// do the waiters on them run. Evaluated one by one, a's change would wake r
// behind s.
//
// IEEE 1800-2009 4.5 (SystemVerilog-1800-2009.txt L3405-3407):
//   "while (region is nonempty) { E = any event from region; remove E from
//   the region;"
// IEEE 1800-2009 4.7 (L3465-3466):
//   "One source of nondeterminism is the fact that active events can be taken
//   off the Active or Reactive event region and processed in any order."
// IEEE 1800-2009 4.9.1 (L3507-3509): "A continuous assignment statement (see
//   10.3) corresponds to a process, sensitive to the source elements in the
//   expression. When the value of the expression changes, it causes an active
//   update event to be added to the event region, using current values to
//   determine the target."
//
// The text leaves the order of the Active events open; llg chooses the order
// above. Time 0 is left out: until the first Active queue of the run is empty
// every assignment is evaluated on its own (T1-D15, T0-D2).
`timescale 1ns/1ns
module m(input logic [7:0] d, input logic [7:0] e, output logic [7:0] s,
         output logic [7:0] r);
  logic [7:0] x, a;
  assign x = d + 8'd1;
  assign s = x ^ 8'h0f;
  assign a = d - 8'd1;
  assign r = a ^ e;
endmodule

module tb;
  logic [7:0] d, e;
  wire [7:0] s, r;
  m u(.d(d), .e(e), .s(s), .r(r));
  always @(u.x) if ($time > 0) $display("%0t x=%h", $time, u.x);
  always @(s) if ($time > 0) $display("%0t s=%h", $time, s);
  always @(r) if ($time > 0) $display("%0t r=%h", $time, r);
  initial begin
    d = 8'h10;
    e = 8'h00;
    #1 d = 8'h20;
    #1 e = 8'h01;
    #1 d = 8'h30;
    e = 8'h02;
    #1 e = 8'h03;
    d = 8'h40;
    #1 $finish;
  end
endmodule
