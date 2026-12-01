// Decision AC-D2: a static function with static variables called in a
// concurrent assertion is rejected: its variables keep their values between
// calls, and llg does not show that the function preserves no state. A
// static function without variables, or an automatic one, is evaluated.
//
// IEEE 1800-2009 16.6 (SystemVerilog-1800-2009.txt L21549): "Functions shall
// be automatic (or preserve no state information) and have no side
// effects." Some simulators accept the call and keep the count across calls
// (how often they call it per evaluation is their own).
`timescale 1ns/1ps
module tb;
  logic clk = 0;
  logic [7:0] a = 0;
  function int count(input logic [7:0] v);
    int c;
    c = c + 1;
    return c;
  endfunction
  a1 : assert property (@(posedge clk) count(a) < 3) else $display("%0t fail", $time);
  always #5 clk = ~clk;
  always @(posedge clk) a <= a + 8'd1;
  initial begin
    repeat (5) @(negedge clk);
    $display("done");
    $finish;
  end
endmodule
