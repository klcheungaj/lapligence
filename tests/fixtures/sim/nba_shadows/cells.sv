// Cells of one unpacked array that different procedures update, each at a
// constant index, keep shadows of their own: the generate loop's stages of
// `pipe` and the two procedures of `pair`. The cell a combinational procedure
// stores (`pipe[0]`) and an array one procedure also updates at a run-time
// index (`mixed`) keep the ordinary stores. Readers: a continuous assignment
// of one cell, one at a run-time index, a waiter on a cell, a whole-array
// copy and a whole-array comparison. The inputs change between the edges.
`timescale 1ns / 1ns
module stage #(
    parameter int N = 4
) (
    input logic clk,
    input logic [3:0] din,
    input logic [1:0] sel,
    output logic [3:0] last,
    output logic [3:0] picked
);
  logic [3:0] pipe[N];
  always_comb pipe[0] = din;
  for (genvar j = 1; j < N; j++) begin : g
    always_ff @(posedge clk) pipe[j] <= pipe[j-1] + 4'(j);
  end
  assign last = pipe[N-1];
  assign picked = pipe[sel];
endmodule

module tb;
  bit clk = 0;
  logic [3:0] din = 0;
  logic [1:0] sel = 0;
  int i = 0;
  wire [3:0] last0, picked0, last1, picked1, last2, picked2;
  logic [3:0] pair[0:1] = '{default: 4'd0};
  logic [3:0] mixed[0:3] = '{default: 4'd0};
  logic [3:0] copy[4];
  stage u0 (.clk(clk), .din(din), .sel(sel), .last(last0), .picked(picked0));
  stage u1 (.clk(clk), .din(din ^ 4'h5), .sel(sel), .last(last1), .picked(picked1));
  stage u2 (.clk(clk), .din(din), .sel(sel), .last(last2), .picked(picked2));
  always @(posedge clk) pair[0] <= pair[1] + 4'd1;
  always @(posedge clk) pair[1] <= din;
  always @(posedge clk) mixed[1] <= din;
  always @(posedge clk) mixed[i] <= mixed[i] + 4'd3;
  always @(u0.pipe[2]) if ($time != 0) $display("%0t u0.pipe2=%0d", $time, u0.pipe[2]);
  always @(posedge clk) $strobe("%0t pair=%0d,%0d", $time, pair[0], pair[1]);
  always @(negedge clk) if ($time != 0) begin
    copy = u1.pipe;
    $display("%0t u0=%0d,%0d,%0d,%0d copy=%0d,%0d,%0d,%0d last=%0d/%0d picked=%0d/%0d same=%0d/%0d mixed=%0d,%0d,%0d,%0d",
             $time, u0.pipe[0], u0.pipe[1], u0.pipe[2], u0.pipe[3], copy[0], copy[1], copy[2],
             copy[3], last0, last1, picked0, picked1, u0.pipe == u1.pipe, u0.pipe == u2.pipe,
             mixed[0], mixed[1], mixed[2], mixed[3]);
  end
  initial begin
    for (int k = 0; k < 12; k++) begin
      #5 clk = 1;
      #3 din = din + 4'd3;
      sel = sel + 2'd1;
      i = (i + 1) % 4;
      #2 clk = 0;
    end
    #1 $finish;
  end
endmodule
