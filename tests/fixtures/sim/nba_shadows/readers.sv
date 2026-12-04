// Procedures on one clock read each other's nonblocking targets: every read
// in the Active region sees the values before the edge, whichever procedure
// runs first. The clock starts at time 1, after every procedure waits.
`timescale 1ns / 1ns
module tb;
  logic clk;
  logic [7:0] x = 8'h01;
  logic [7:0] y = 8'h80;
  logic [7:0] p0 = 8'h00;
  logic [7:0] p1 = 8'h00;
  logic [7:0] p2 = 8'h00;
  logic [7:0] acc = 8'h00;

  always @(posedge clk) x <= y;
  always @(posedge clk) y <= x;
  always @(posedge clk) begin
    p2 <= p1;
    p1 <= p0;
    p0 <= x ^ y;
  end
  always @(posedge clk) acc <= acc + p2;
  always @(posedge clk) $display("%0t before: x=%h y=%h p=%h,%h,%h acc=%h", $time, x, y, p0, p1, p2, acc);
  always @(negedge clk) $display("%0t after: x=%h y=%h p=%h,%h,%h acc=%h", $time, x, y, p0, p1, p2, acc);

  initial begin
    #1 clk = 0;
    repeat (5) begin
      #4 clk = 1;
      #6 clk = 0;
    end
    $finish;
  end
endmodule
