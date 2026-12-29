// Decision T1-D20 (llg's order): at time 0 a reader of a copy inside one
// module instance reads the copy's source, also where the copy has not run
// yet: here the module's `initial` procedure runs after the testbench wrote
// the input port at time 0 and before the copies of that port ran, and llg
// prints the port's value through each copy. A continuous assignment is also
// evaluated at time 0, and active events run in any order, so a simulator may
// print the copies' start values instead (x for the net, 0 for the two-state
// variable). A copy of a variable with a declaration initializer reads the
// initialized value either way (T0-D1).
//
// IEEE 1800-2009 4.9.1 (SystemVerilog-1800-2009.txt L3509-3510): "A continuous
//   assignment process is also evaluated at time 0 in order to propagate
//   constant values."
// IEEE 1800-2009 4.7 (L3465-3466):
//   "One source of nondeterminism is the fact that active events can be taken
//   off the Active or Reactive event region and processed in any order."
`timescale 1ns/1ns
module copies (input logic [7:0] a);
  logic [7:0] q = 8'h5a;
  wire [7:0] wq = q;
  wire [7:0] wa;
  assign wa = a;
  bit [7:0] ba;
  assign ba = a;
  wire [3:0] wh;
  assign wh = wa[7:4];
  initial begin
    $display("start wq=%h wa=%h ba=%h wh=%h", wq, wa, ba, wh);
    #1 $display("1 wq=%h wa=%h ba=%h wh=%h", wq, wa, ba, wh);
  end
endmodule

module tb;
  logic [7:0] a;
  copies u(.a(a));
  initial begin
    a = 8'hx3;
    #2 a = 8'h3c;
    #1 $display("3 a=%h", a);
    $finish;
  end
endmodule
