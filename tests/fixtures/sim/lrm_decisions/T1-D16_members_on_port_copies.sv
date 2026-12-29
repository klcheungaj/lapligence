// Decision T1-D16 (port copies): plain clocked processes whose event controls
// name input ports connected to one source wait as one process. An input port
// that keeps a variable of its own (a `logic` port of a `bit` clock, or a
// port whose source starts at 0 rather than x: decisions A21-D1, A21-D2)
// follows its source through the port's continuous assignment, and every such
// port of one source holds the same value after the same assignments: an edge
// on one is an edge on all, in the same time step. So the processes behind
// these ports run at every edge of the source, once per edge, also on the
// edge the reset's initialization makes at time 0, and read their own port's
// new value; only their order among the processes that edge wakes is the
// tool's (4.7). The testbench prints what they stored.
//
// IEEE 1800-2009 4.9.6 (SystemVerilog-1800-2009.txt L3574-3580):
//   "Ports connect processes through implicit continuous assignment
//   statements or implicit bidirectional connections. [...] If an input
//   port, then a continuous assignment from an outside expression to a local
//   (input) net or variable"
// IEEE 1800-2009 4.9.1 (L3507-3511):
//   "A continuous assignment statement (see 10.3) corresponds to a process,
//   sensitive to the source elements in the expression. When the value of the
//   expression changes, it causes an active update event to be added to the
//   event region, using current values to determine the target. A continuous
//   assignment process is also evaluated at time 0 in order to propagate
//   constant values."
// IEEE 1800-2009 4.7 (L3465-3466):
//   "active events can be taken off the Active or Reactive event region and
//   processed in any order."
`timescale 1ns/1ns
module flop #(parameter int ID = 0) (input logic clk, input logic rst_n,
                                     input logic [3:0] d, output logic [3:0] q);
  int edges;
  always_ff @(posedge clk or negedge rst_n) begin
    edges <= edges + 1;
    if (!rst_n) q <= 4'(ID);
    else q <= d + 4'd1;
  end
endmodule

module tb;
  bit clk;
  logic rst_n = 1'b0;
  logic rst_x;
  logic [3:0] q[3];
  logic [3:0] r;
  for (genvar i = 0; i < 3; i++) begin : g
    if (i == 0) begin : h
      flop #(i) c (.clk(clk), .rst_n(rst_n), .d(q[2]), .q(q[i]));
    end else begin : t
      flop #(i) c (.clk(clk), .rst_n(rst_n), .d(q[i - 1]), .q(q[i]));
    end
  end
  flop #(9) x (.clk(clk), .rst_n(rst_x), .d(r), .q(r));

  task automatic show;
    $display("%0t q %0d %0d %0d r %0d edges %0d %0d %0d %0d", $time, q[0], q[1], q[2], r,
             g[0].h.c.edges, g[1].t.c.edges, g[2].t.c.edges, x.edges);
  endtask

  initial begin
    #1 show();
    rst_x = 1'b0;
    #1 show();
    rst_n = 1'b1;
    rst_x = 1'b1;
    repeat (3) begin
      #1 clk = 1'b1;
      #1 show();
      clk = 1'b0;
    end
    rst_n = 1'b0;
    #1 show();
    $finish;
  end
endmodule
