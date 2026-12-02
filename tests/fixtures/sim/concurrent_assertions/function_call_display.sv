// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/function_call_display.sv
// IEEE 1800-2009 16.6: a display task in a function called from a concurrent
// assertion is a side effect; lowering rejects the call (decision AC-D2).
`timescale 1ns/1ps
module tb;
  logic clk = 0;
  logic [7:0] a = 0;
  function automatic bit shout(input logic [7:0] v);
    $display("%0t shout(%0d)", $time, v);
    return 1'b1;
  endfunction
  a1 : assert property (@(posedge clk) a < 8'd9 |-> shout(a)) else $display("%0t fail", $time);
  always #5 clk = ~clk;
  always @(posedge clk) a <= a + 8'd1;
  initial begin
    repeat (3) @(negedge clk);
    $finish;
  end
endmodule
