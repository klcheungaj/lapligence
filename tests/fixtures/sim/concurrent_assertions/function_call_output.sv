// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/function_call_output.sv
// IEEE 1800-2009 16.6: "Functions that appear in expressions shall not
// contain output or ref arguments (const ref is allowed)." The frontend
// rejects the call at its location.
`timescale 1ns/1ps
module tb;
  logic clk = 0;
  logic [7:0] a = 0, copy;
  function automatic bit take(input logic [7:0] v, output logic [7:0] q);
    q = v;
    return 1'b1;
  endfunction
  a1 : assert property (@(posedge clk) take(a, copy)) else $display("%0t fail", $time);
  always #5 clk = ~clk;
  initial begin
    repeat (3) @(negedge clk);
    $finish;
  end
endmodule
