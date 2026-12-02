// Decision T1-D15: combinational logic settles before other processes run.
// A process that only computes stores from what it is sensitive to (a
// zero-delay continuous assignment, port connection or gate, an always_comb,
// always_latch or always @* procedure without any other effect) is evaluated
// before any other pending Active process once one of its inputs has changed,
// and such processes are evaluated in dependency order: a process that
// computes an operand of another one first. So
//   - logic whose inputs change together is evaluated once and shows no
//     intermediate value: a waiter on its output counts one change, or none
//     when the changes cancel;
//   - a process that waits on a signal and reads logic computed from that
//     signal reads the new value;
//   - a process scheduled for the same time as the process that changed the
//     inputs, and run after it, reads the new outputs.
//
// IEEE 1800-2009 4.5 (SystemVerilog-1800-2009.txt L3405-3407):
//   "while (region is nonempty) { E = any event from region; remove E from
//   the region;"
// IEEE 1800-2009 4.7 (L3465-3466):
//   "One source of nondeterminism is the fact that active events can be taken
//   off the Active or Reactive event region and processed in any order."
// IEEE 1800-2009 4.8 (L3475-3486), about `assign p = q;` and a process that
// executes `#1 q = 0; $display(p);`:
//   "The simulator is correct in displaying either a 1 or a 0."
// IEEE 1800-2009 4.9.1 (L3507-3509):
//   "A continuous assignment statement (see 10.3) corresponds to a process,
//   sensitive to the source elements in the expression. When the value of the
//   expression changes, it causes an active update event to be added to the
//   event region, using current values to determine the target."
//
// Among pending processes of this kind, one that computes an operand of
// another comes first; those with no such order between them are evaluated
// in the order their inputs were written, and those that one write wakes in
// the order they are declared.
//
// The text leaves the order of Active events open; llg chooses the order
// above. This case observes continuous assignments against other processes,
// the number of changes a waiter sees on the output of continuous
// assignments, always_comb and always @* logic, and the order in which
// waiters on the outputs of unrelated assignments run. It does not observe a
// procedure that waits on the same signal as an always_comb or always @*
// procedure and reads what that procedure writes: there llg evaluates the
// combinational procedure first, while a simulator that keeps such procedures
// in declaration order lets a waiter declared before it read the old value.
`timescale 1ns/1ns
module tb;
  logic a, b;

  // Two inputs meet again one level later: the reader is declared before
  // the logic that computes its operand (1, 3), or after it (2, 4).
  wire x1, y1;
  assign y1 = x1 ^ b;
  assign x1 = a;
  wire x2, y2;
  assign x2 = a;
  assign y2 = x2 ^ b;
  logic x3, y3;
  always_comb y3 = x3 ^ b;
  always_comb x3 = a;
  logic x4, y4;
  always @* x4 = a;
  always @* y4 = x4 ^ b;
  // Three levels, declared from the last to the first.
  wire x5, m5, y5;
  assign y5 = m5 ^ b;
  assign m5 = x5;
  assign x5 = a;

  integer n1 = 0, n2 = 0, n3 = 0, n4 = 0, n5 = 0;
  always @(y1) n1 = n1 + 1;
  always @(y2) n2 = n2 + 1;
  always @(y3) n3 = n3 + 1;
  always @(y4) n4 = n4 + 1;
  always @(y5) n5 = n5 + 1;

  // A waiter on an input reads logic computed from that input.
  wire inv;
  logic seen;
  always @(a) seen = inv;
  assign inv = ~a;

  // Logic behind a register: a waiter on one output reads another one.
  logic clk = 1'b0;
  logic [3:0] q = 4'd0;
  wire [3:0] d, e;
  wire p;
  logic [3:0] e_at_d;
  integer ne = 0;
  always @(d) e_at_d = e;
  always @(e) ne = ne + 1;
  assign e = d ^ {4{p}};
  assign p = ~q[0];
  assign d = q + 4'd1;
  always @(posedge clk) q <= d;

  task show(input [8*2-1:0] step);
    $display("%0s n=%0d %0d %0d %0d %0d y=%b%b%b%b%b seen=%b e_at_d=%0d ne=%0d",
             step, n1, n2, n3, n4, n5, y1, y2, y3, y4, y5, seen, e_at_d, ne);
  endtask

  // Blocking writes: both inputs change in one process turn.
  initial begin
    a = 1'b0;
    b = 1'b0;
    #2 a = 1'b1;
    b = 1'b1;
    #2 b = 1'b0;
    a = 1'b0;
    #2 a = 1'b1;
    #2 b = 1'b1;
  end
  // Nonblocking writes: both inputs change in one update batch.
  initial begin
    #10 a <= 1'b0;
    b <= 1'b0;
    #2 b <= 1'b1;
    a <= 1'b1;
  end
  // Scheduled for the times of the writes above, after the writers.
  initial begin
    #2 $display("same time: y1=%b y2=%b y5=%b inv=%b", y1, y2, y5, inv);
    #4 $display("same time: y1=%b y2=%b y5=%b inv=%b", y1, y2, y5, inv);
  end
  initial begin
    #1 show("t1");
    #2 show("t3");
    #2 show("t5");
    #2 show("t7");
    #2 show("t9");
    #2 show("tb");
    #2 show("td");
    #1 clk = 1'b1;
    #1 show("c1");
    clk = 1'b0;
    #1 clk = 1'b1;
    #1 show("c2");
    clk = 1'b0;
    #1 clk = 1'b1;
    #1 show("c3");
  end

  // Assignments with no path between them, seen by waiters on their outputs.
  // One write wakes r1, r2 and r3: declaration order. Separate writes wake
  // nd and nw, or md and me behind a common operand: the order of the writes.
  logic s = 1'b0;
  logic wd = 1'b0, we = 1'b0, k = 1'b1, vd = 1'b0, ve = 1'b0;
  wire r1, r2, r3, nd, nw, g, md, me;
  assign r1 = s;
  assign r2 = s;
  assign r3 = s;
  assign nd = wd;
  assign nw = we;
  assign g = k;
  assign md = vd & g;
  assign me = ve & g;
  always @(r1) if ($time > 0) $display("%0t r1", $time);
  always @(r2) if ($time > 0) $display("%0t r2", $time);
  always @(r3) if ($time > 0) $display("%0t r3", $time);
  always @(nd) if ($time > 0) $display("%0t nd", $time);
  always @(nw) if ($time > 0) $display("%0t nw", $time);
  always @(md) if ($time > 0) $display("%0t md", $time);
  always @(me) if ($time > 0) $display("%0t me", $time);
  initial begin
    #30 s = 1'b1;
    #1 s = 1'b0;
    #1 s = 1'b1;
    #1 we = 1'b1;
    wd = 1'b1;
    #1 wd = 1'b0;
    we = 1'b0;
    #1 we = 1'b1;
    wd = 1'b1;
    #1 ve = 1'b1;
    vd = 1'b1;
    #1 vd = 1'b0;
    ve = 1'b0;
    #1 ve = 1'b1;
    vd = 1'b1;
    #1 $finish;
  end
endmodule
