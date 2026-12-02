// Decision SB-D1: a disable condition is evaluated with current values when
// the attempt is evaluated in the Observed region, so a reset that a
// nonblocking or blocking assignment changes at the attempt's clock edge
// counts with its new value: set, the attempt is disabled; released, the
// attempt runs and can fail, or match as a cover. The same holds for a reset
// that reaches the assertion through a port.
//
// IEEE 1800-2009 16.13 (SystemVerilog-1800-2009.txt L24470-24471): "The
// values of variables used in the disable condition are those in the current
// simulation cycle, i.e., not sampled." 16.5 (L21459): "The assertions are
// evaluated during the Observed region."
`timescale 1ns/1ps
module chk (input logic clk, input logic r, input logic [7:0] a);
  c_port : cover property (@(posedge clk) disable iff (r) a == 8'd5)
    $display("%0t c_port hit a=%0d", $time, a);
endmodule
module tb;
  logic clk = 0;
  logic [7:0] a = 0;
  logic rst = 0;
  logic hold = 1;
  logic rel = 1;
  p_set : assert property (@(posedge clk) disable iff (rst) a != 8'd3)
    else $display("%0t p_set fail a=%0d", $time, a);
  p_nba : assert property (@(posedge clk) disable iff (rst) a != 8'd4)
    else $display("%0t p_nba fail a=%0d", $time, a);
  p_blk : assert property (@(posedge clk) disable iff (hold) a != 8'd6)
    else $display("%0t p_blk fail a=%0d", $time, a);
  always #5 clk = ~clk;
  always @(posedge clk) begin
    a <= a + 8'd1;
    if (a == 8'd3) rst <= 1'b1;
    if (a == 8'd4) rst <= 1'b0;
  end
  always @(posedge clk) if (a == 8'd6) hold = 1'b0;
  chk u (.clk(clk), .r(rel), .a(a));
  initial begin
    repeat (6) @(posedge clk);
    rel = 1'b0;
  end
  initial begin
    repeat (8) @(negedge clk);
    $display("done");
    $finish;
  end
endmodule
