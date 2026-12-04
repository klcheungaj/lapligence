// Clock domains: plain clocked processes on both edges of one clock, in the
// testbench and in three instances of one module, each printing at every
// edge. One domain per edge; each runs its members in declaration order, the
// testbench's processes before the instances', the instances in their order.
`timescale 1ns/1ns
module stage #(parameter int ID = 0) (
    input logic clk,
    input logic [7:0] d,
    output logic [7:0] q
);
  logic [7:0] seen;
  always @(posedge clk) begin
    seen = d + 8'(ID);
    $display("%0t stage%0d pos d=%0d q=%0d seen=%0d", $time, ID, d, q, seen);
  end
  always_ff @(posedge clk) q <= d + 8'(ID);
  always_ff @(negedge clk) $display("%0t stage%0d neg q=%0d", $time, ID, q);
endmodule

module tb;
  bit clk;
  logic [7:0] a = 0;
  logic [7:0] q0, q1, q2;
  always @(posedge clk) $display("%0t tb.p1 a=%0d", $time, a);
  stage #(1) s0 (clk, a, q0);
  stage #(2) s1 (clk, q0, q1);
  always @(posedge clk) $display("%0t tb.p2 q1=%0d", $time, q1);
  stage #(3) s2 (clk, q1, q2);
  always @(negedge clk) $display("%0t tb.n1 q2=%0d", $time, q2);
  initial begin
    repeat (4) begin
      #5 clk = 1'b1;
      #5 clk = 1'b0;
      a = a + 8'd10;
    end
    #1 $display("%0t end q0=%0d q1=%0d q2=%0d", $time, q0, q1, q2);
    $finish;
  end
endmodule
