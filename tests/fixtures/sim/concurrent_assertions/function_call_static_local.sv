// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/function_call_static_local.sv
// IEEE 1800-2009 16.6: "Functions shall be automatic (or preserve no state
// information)". An automatic function that updates a static variable keeps
// state between calls; lowering rejects the call (decision AC-D2).
`timescale 1ns/1ps
module tb;
  logic clk = 0;
  logic [7:0] a = 0;
  function automatic int count(input logic [7:0] v);
    static int c = 0;
    c++;
    return c;
  endfunction
  a1 : assert property (@(posedge clk) count(a) < 3) else $display("%0t fail", $time);
  always #5 clk = ~clk;
  always @(posedge clk) a <= a + 8'd1;
  initial begin
    repeat (5) @(negedge clk);
    $finish;
  end
endmodule
