// Clock domain members that each update one cell of a shared array at a
// constant index (a generate loop's stages), and members that read one cell
// of it or of an array with more cells than a member watches one by one.
// The input changes now and then, so most of their turns are idle.
`timescale 1ns / 1ns
module chain #(
    parameter int N = 5
) (
    input logic clk,
    input logic [7:0] d,
    output logic [7:0] q
);
  logic [7:0] st[N];
  always @(posedge clk) st[0] <= d;
  for (genvar j = 1; j < N; j++) begin : g
    always @(posedge clk) st[j] <= st[j-1] ^ 8'(j);
  end
  always @(posedge clk) q <= st[N-1];
endmodule

module tb;
  bit clk = 0;
  logic [7:0] d = 0;
  wire [7:0] q0, q1;
  logic [7:0] big[0:99];
  logic [7:0] tap = 0;
  chain u0 (.clk(clk), .d(d), .q(q0));
  chain u1 (.clk(clk), .d(d + 8'd1), .q(q1));
  always @(posedge clk) big[10] <= d;
  always @(posedge clk) big[90] <= big[10];
  always @(posedge clk) tap <= big[90];
  initial begin
    for (int k = 1; k <= 100; k++) begin
      if (k % 20 == 0) d = d + 8'd7;
      #5 clk = 1;
      #5 clk = 0;
      if (k % 10 == 0)
        $display("%0d: q0=%0h q1=%0h tap=%0h st=%0h,%0h,%0h,%0h,%0h", k, q0, q1, tap, u0.st[0],
                 u0.st[1], u0.st[2], u0.st[3], u0.st[4]);
    end
    $finish;
  end
endmodule
