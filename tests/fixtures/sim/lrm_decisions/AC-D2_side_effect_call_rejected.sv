// Decision AC-D2: a function with side effects or kept state called in a
// concurrent assertion is a compile error. Here the function writes a module
// variable. llg evaluates assertion calls inline in the read-only assertion
// evaluation and cannot run a write there.
//
// IEEE 1800-2009 16.6 (SystemVerilog-1800-2009.txt L21546-21549):
// "Expressions are allowed to include function calls, but the following
// semantic restrictions are imposed: ... Functions shall be automatic (or
// preserve no state information) and have no side effects." Some simulators
// accept the call and perform the write.
`timescale 1ns/1ps
module tb;
  logic clk = 0;
  logic [7:0] a = 0, seen = 0;
  function automatic bit note(input logic [7:0] v);
    seen = v;
    return 1'b1;
  endfunction
  a1 : assert property (@(posedge clk) note(a)) else $display("%0t fail", $time);
  always #5 clk = ~clk;
  always @(posedge clk) a <= a + 8'd1;
  initial begin
    repeat (3) @(negedge clk);
    $display("seen=%0d", seen);
    $finish;
  end
endmodule
