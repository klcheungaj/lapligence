// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/function_call_random.sv
// IEEE 1800-2009 16.6: a function called from a concurrent assertion that
// draws a random number changes the random state, a side effect; lowering
// rejects the call, here in a `disable iff` condition (decision AC-D2).
`timescale 1ns/1ps
module tb;
  logic clk = 0;
  logic [7:0] a = 0;
  function automatic bit coin(input logic [7:0] v);
    return v[0] ^ $urandom_range(1);
  endfunction
  a1 : assert property (@(posedge clk) disable iff (coin(a)) a != 8'd200) else $display("%0t fail", $time);
  always #5 clk = ~clk;
  always @(posedge clk) a <= a + 8'd1;
  initial begin
    repeat (3) @(negedge clk);
    $finish;
  end
endmodule
