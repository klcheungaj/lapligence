// Decision T1-D15: combinational logic settles before other processes run.
// Here a testbench process and design processes wait for the same clock
// edge, the design processes behind a continuous assignment or a port
// connection of the clock, and the testbench process writes design inputs
// with blocking assignments in that edge:
//   - the continuous assignment of the clock is evaluated before the
//     testbench process runs, so the design process it wakes stands behind
//     the testbench process among the pending processes;
//   - the continuous assignments of the inputs the testbench process writes
//     are evaluated before that design process runs.
// So the design process reads the values written in that edge, at every
// edge: the reset released in the edge of 3 ns is read as 0 in that edge,
// and the data written in an edge is the data registered in it.
//
// IEEE 1800-2009 4.7 (SystemVerilog-1800-2009.txt L3465-3466):
//   "One source of nondeterminism is the fact that active events can be taken
//   off the Active or Reactive event region and processed in any order."
// IEEE 1800-2009 4.8 (L3475-3486), about `assign p = q;` and a process that
// executes `#1 q = 0; $display(p);`:
//   "The simulator is correct in displaying either a 1 or a 0."
// IEEE 1800-2009 4.9.1 (L3507-3511):
//   "A continuous assignment statement (see 10.3) corresponds to a process,
//   sensitive to the source elements in the expression. When the value of the
//   expression changes, it causes an active update event to be added to the
//   event region, using current values to determine the target. A continuous
//   assignment process is also evaluated at time 0 in order to propagate
//   constant values. This includes implicit continuous assignments inferred
//   from port connections (see 4.9.6)."
// IEEE 1800-2009 4.9.6 (L3574-3580):
//   "Ports connect processes through implicit continuous assignment
//   statements or implicit bidirectional connections. [...] If an input port,
//   then a continuous assignment from an outside expression to a local
//   (input) net or variable"
//
// The text leaves the order of these Active events open (the testbench
// races the design); llg chooses the order above. The case observes a
// design process behind explicit continuous assignments, behind the input
// ports of a module whose formals are nets, and behind the input ports of a
// module that holds a concurrent assertion (its variable formals stay
// continuous assignments from actuals with declaration initializers,
// decision A21-D1). It does not observe a design process that waits on the
// testbench's own clock variable: two processes waiting on one signal race
// without any combinational logic between them.
`timescale 1ns/1ns
module lane_nets (
    input wire clk,
    input wire rst,
    input wire [3:0] d
);
  logic [3:0] q = 4'd0;
  always @(posedge clk) begin
    $display("%0t nets rst=%b d=%0d", $time, rst, d);
    if (!rst) q <= d;
  end
endmodule

module lane_checked (
    input logic clk,
    input logic rst,
    input logic [3:0] d
);
  logic [3:0] q = 4'd0;
  always @(posedge clk) begin
    $display("%0t checked rst=%b d=%0d", $time, rst, d);
    if (!rst) q <= d;
  end
  bounded: assert property (@(posedge clk) disable iff (rst) q <= 4'd5);
endmodule

module tb;
  logic clk = 1'b0;
  logic rst = 1'b1;
  logic [3:0] d = 4'd0;

  wire cw;
  wire rw;
  wire [3:0] dw;
  assign cw = clk;
  assign rw = rst;
  assign dw = d;
  logic [3:0] q = 4'd0;
  always @(posedge cw) begin
    $display("%0t assigns rst=%b d=%0d", $time, rw, dw);
    if (!rw) q <= dw;
  end

  lane_nets n (.clk(clk), .rst(rst), .d(d));
  lane_checked c (.clk(clk), .rst(rst), .d(d));

  always #1 clk = ~clk;

  initial begin
    repeat (2) @(posedge clk);
    rst = 1'b0;
    repeat (5) begin
      @(posedge clk);
      d = d + 4'd1;
    end
    #1 $display("%0t end q=%0d %0d %0d", $time, q, n.q, c.q);
    $finish;
  end
endmodule
