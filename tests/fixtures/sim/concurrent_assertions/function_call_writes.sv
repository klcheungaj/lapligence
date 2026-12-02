// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/function_call_writes.sv
// IEEE 1800-2009 16.6: a function in an assertion expression shall have no
// side effects; writing a module variable is one, so lowering rejects the
// call at the assertion (decision AC-D2).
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
