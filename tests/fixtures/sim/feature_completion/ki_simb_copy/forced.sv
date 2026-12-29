`timescale 1ns/1ns
// A copy that the testbench forces keeps its storage and its process: its
// readers see the forced value, and the source's again after the release. A
// copy of the forced copy reads it, and a copy nothing forces is forwarded.
module m (input logic clk);
  logic [7:0] q = 8'h00;
  wire [7:0] w;
  assign w = q;
  wire [7:0] w2;
  assign w2 = w;
  wire [7:0] k;
  assign k = q;
  always_ff @(posedge clk) q <= q + 8'h01;
  always @(negedge clk) if ($time > 0) $display("%0t w2=%h k=%h", $time, w2, k);
endmodule

module tb;
  logic clk = 1'b0;
  m u(.clk(clk));
  always #5 clk = ~clk;
  initial begin
    #12 force u.w = 8'haa;
    #20 release u.w;
    #20 force u.q = 8'h55;
    #20 release u.q;
    #20 $finish;
  end
endmodule
