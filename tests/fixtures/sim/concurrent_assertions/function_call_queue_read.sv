// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/function_call_queue_read.sv
// IEEE 1800-2009 16.6.1 excludes dynamic arrays and queues from assertion
// expressions, and a function called there reads sampled values (decision
// AC-D1): llg keeps no sampled value of a queue, so a body that reads one
// is rejected with its location.
`timescale 1ns/1ps
module tb;
  logic clk = 0;
  logic [7:0] a = 0;
  int pending[$];
  function automatic bit empty_now();
    return pending.size() == 0;
  endfunction
  a1 : assert property (@(posedge clk) a > 8'd1 |-> empty_now()) else $display("%0t fail", $time);
  always #5 clk = ~clk;
  always @(posedge clk) a <= a + 8'd1;
  initial begin
    repeat (3) @(negedge clk);
    $finish;
  end
endmodule
