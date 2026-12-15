// Decision T1-D17 (portable): however the Active events of combinational
// logic are ordered, its outputs settle in the time slot in which its inputs
// changed, before any later region. Logic whose intermediates only the logic
// of its own module instance reads (t1, t2, t3, t4) is evaluated in groups in
// llg; every reader here sees only settled values, so the output is the same
// in any order the text allows: $strobe and $monitor print in the Postponed
// region, a clocked process reads outputs whose inputs changed half a clock
// earlier, and a concurrent assertion samples them in the Preponed region.
//
// IEEE 1800-2009 4.4.2.9 (SystemVerilog-1800-2009.txt L3210): "$monitor,
//   $strobe and other similar events are scheduled in the Postponed region."
// IEEE 1800-2009 4.7 (L3465-3466):
//   "One source of nondeterminism is the fact that active events can be taken
//   off the Active or Reactive event region and processed in any order."
// IEEE 1800-2009 16.5 (L21447): "All variables in a concurrent assertion use
//   the value sampled in the Preponed region of a time slot".
`timescale 1ns/1ns
module logic_of(input logic [7:0] a, input logic [7:0] b, output logic [7:0] y,
                output logic [7:0] z);
  logic [7:0] t1, t2, t3, t4;
  assign t1 = a ^ b;
  assign t2 = a + b;
  assign t3 = t1 & t2;
  assign t4 = t1 | 8'h0f;
  assign y = t3 - t4;
  always_comb z = (a << 1) ^ y;
endmodule

module tb;
  logic clk = 1'b0;
  logic [7:0] a, b;
  wire [7:0] y, z;
  logic [7:0] seen;
  logic_of u(.a(a), .b(b), .y(y), .z(z));
  always #5 clk = ~clk;
  always @(posedge clk) begin
    seen <= y;
    $display("%0t clocked y=%h z=%h", $time, y, z);
  end
  assert property (@(posedge clk) z == ((a << 1) ^ y))
    else $display("%0t assertion failed", $time);
  initial $monitor("%0t monitor y=%h z=%h", $time, y, z);
  initial begin
    a = 8'h12;
    b = 8'h34;
    #3 $strobe("%0t strobe y=%h z=%h", $time, y, z);
    @(negedge clk);
    a = 8'h40;
    b = 8'h41;
    $strobe("%0t strobe y=%h z=%h", $time, y, z);
    @(negedge clk);
    b = 8'h07;
    a = 8'h99;
    a = 8'h98;
    $strobe("%0t strobe y=%h z=%h", $time, y, z);
    @(negedge clk);
    a = 8'h00;
    a = 8'h98;
    $strobe("%0t strobe y=%h z=%h", $time, y, z);
    @(negedge clk);
    $display("%0t seen %h", $time, seen);
    $finish;
  end
endmodule
