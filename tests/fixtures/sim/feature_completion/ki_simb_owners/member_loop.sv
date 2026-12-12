`timescale 1ns/1ns
// Two combinational members feed each other until the value reaches 50.
module tb;
  logic [7:0] a;
  logic [7:0] b;
  logic go = 1'b0;
  always_comb a = go ? ((b < 8'd50) ? b + 8'd1 : b) : 8'd0;
  assign b = a;
  initial begin
    #1 go = 1'b1;
    #1 $display("a=%0d b=%0d", a, b);
    $finish;
  end
endmodule
