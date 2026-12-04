// Decision T1-D16: plain clocked processes woken by one event run in
// declaration order. An `always @(e) s` or `always_ff @(e) s` procedure whose
// event control lists signals with their edges, and whose statement only
// stores into variables no other process reads, makes nonblocking
// assignments and prints, runs, at every occurrence of the event, after the
// processes of the same list declared before it in its module and before
// those declared after it; the processes of a module instance come after
// those of the module that instantiates it, and instances in their order.
// So prints keep that order at every edge, and of several nonblocking
// assignments to one variable in one time step, the last declared writer's
// update is performed last.
//
// IEEE 1800-2009 4.5 (SystemVerilog-1800-2009.txt L3405-3407):
//   "execute_region { while (region is nonempty) { E = any event from region;
//   remove E from the region;"
// IEEE 1800-2009 4.6 (L3439-3443):
//   "a) Statements within a begin-end block shall be executed in the order in
//   which they appear in that begin-end block. [...] b) Nonblocking
//   assignment updates shall be performed in the order the statements were
//   executed"
// IEEE 1800-2009 4.7 (L3465-3466):
//   "One source of nondeterminism is the fact that active events can be taken
//   off the Active or Reactive event region and processed in any order."
// IEEE 1800-2009 9.2 (L11070):
//   "There shall be no implied order of execution between initial and always
//   procedures."
//
// The text leaves the order of the processes one event wakes open; llg
// chooses the order above. This case observes processes of one list in the
// testbench and in two instances, the processes of a second edge, and two
// processes that update one variable. It does not observe processes of
// different lists on one signal, or a process that is not of this kind next
// to them: their order is not part of the decision.
`timescale 1ns/1ns
module unit #(parameter int ID = 0) (input logic clk, input logic [3:0] d);
  logic [3:0] last;
  always @(posedge clk) begin
    last = d;
    $display("%0t u%0d.a d=%0d", $time, ID, last);
  end
  always_ff @(posedge clk) $display("%0t u%0d.b", $time, ID);
  always @(negedge clk) $display("%0t u%0d.n", $time, ID);
endmodule

module tb;
  bit clk;
  logic [3:0] d = 0;
  logic [3:0] w = 0;
  always @(posedge clk) $display("%0t tb.first", $time);
  unit #(1) u1 (clk, d);
  always @(posedge clk) w <= d;
  always @(posedge clk) w <= d + 4'd8;
  unit #(2) u2 (clk, d);
  always @(posedge clk) $display("%0t tb.last w=%0d", $time, w);
  always @(negedge clk) $display("%0t tb.n w=%0d", $time, w);
  initial begin
    repeat (4) begin
      #5 clk = 1'b1;
      #5 clk = 1'b0;
      d = d + 4'd1;
    end
    $finish;
  end
endmodule
