// Decision S38-D14 (llg policy): the pass and fail statements of concurrent
// assertions decided in one Observed pass run in the order of the assertions'
// elaboration: a module's own assertions in declaration order (a procedural
// one where its procedure stands), whatever their clocks, the number of
// ticks an attempt took or the event that decided it, then those of its
// generate blocks and of the instances below it, depth first; the attempts
// of one assertion decided together run one after another.
//
// IEEE 1800-2009 4.4.2.5 (SystemVerilog-1800-2009.txt L3168-3169): "The
// Observed region is for evaluation of property expressions when they are
// triggered. During property evaluation, pass/fail code shall be scheduled in
// the Reactive region of the current time slot."
// 4.4.2.6 (L3184-3185): "The Reactive region holds the current reactive region
// set events being evaluated and can be processed in any order."
// 4.7 (L3465-3466): "One source of nondeterminism is the fact that active
// events can be taken off the Active or Reactive event region and processed
// in any order."
//
// The text leaves the order open. The `llg` lines show the policy; the
// `sorted` lines, the same names sorted, are what every conforming simulator
// prints.
`timescale 1ns / 1ns
module child(input logic clk, input logic v);
  s1: assert property (@(posedge clk) v) tb.log.push_back("u.s1");
endmodule
module tb;
  logic clk = 1'b0, clk2 = 1'b0, v = 1'b1, a = 1'b1, c = 1'b0;
  string log[$];
  always #5 clk = ~clk;
  always #5 clk2 = ~clk2;
  child u(clk, v);
  x1: assert property (@(posedge clk) a |=> v) log.push_back("x1");
  x2: assert property (@(posedge clk2) v) log.push_back("x2");
  x3: cover property (@(posedge clk) v) log.push_back("x3");
  always @(posedge clk) begin
    x4: assert property (v) log.push_back("x4");
  end
  x5: assert property (@(posedge clk) !v) else log.push_back("x5");
  x6: assert property (@(posedge clk) accept_on (c) (1'b1 ##2 1'b1)) log.push_back("x6");
  x7: assert property (@(posedge clk) accept_on (c) (1'b1 ##2 1'b1)) log.push_back("x7");
  task automatic show(int step);
    string line, sorted;
    foreach (log[k]) line = {line, " ", log[k]};
    log.sort();
    foreach (log[k]) sorted = {sorted, " ", log[k]};
    $display("llg %0d:%s", step, line);
    $display("sorted %0d:%s", step, sorted);
    log.delete();
  endtask
  initial begin
    #8 show(5);
    #10 show(15);
    #4 c = 1'b1;   // 22: aborts the attempts begun at 5 and 15
    #1 show(22);
    $finish;
  end
endmodule
