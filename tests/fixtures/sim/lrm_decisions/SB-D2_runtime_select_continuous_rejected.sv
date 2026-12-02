// Decision SB-D2: a continuous assignment to a variable through a select
// whose index or bound is not a constant expression is a compile error at
// that target; constant selects stay legal. An output port connected to such
// a select is an implied continuous assignment that llg keeps (A19-D95).
//
// IEEE 1800-2009 10.2, Table 10-1 (SystemVerilog-1800-2009.txt
// L12727-12730), continuous assignment left-hand sides: "Net or variable
// (vector or scalar)", "Constant bit-select of a vector net or packed
// variable", "Constant part-select of a vector net or packed variable",
// "Concatenation or nested concatenation of any of the above left-hand
// sides".
`timescale 1ns/1ps
module tb;
  logic [7:0] v;
  logic [7:0] arr [4];
  logic [1:0] i = 2'd2;
  logic x = 1'b1;
  assign v[3] = x;
  assign arr[i] = {8{x}};
  initial begin
    #1 $display("v=%b arr2=%b", v, arr[2]);
    $finish;
  end
endmodule
