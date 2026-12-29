// Clock domains: registers behind port copies of one clock and of resets
// that start at 0 and at x, in the branches of a generate loop, two levels of
// copies of a clock and a register on the inverted clock. The members behind
// copies of one source wait as one domain; the testbench prints what they
// counted.
`timescale 1ns/1ns
module stage #(parameter int ID = 0) (input logic clk, input logic rst_n,
                                      input logic [7:0] d, output logic [7:0] q);
  int resets;
  int clocks;
  always_ff @(posedge clk or negedge rst_n)
    if (!rst_n) begin
      q <= 8'(ID);
      resets <= resets + 1;
    end else begin
      q <= d + 8'd1;
      clocks <= clocks + 1;
    end
endmodule

module leaf (input bit clk, input logic [7:0] d);
  logic [7:0] seen;
  int wakes;
  always @(posedge clk) begin
    seen <= d;
    wakes <= wakes + 1;
  end
endmodule

module mid (input logic clk, input logic [7:0] d);
  leaf l (.clk(clk), .d(d));
endmodule

module tb;
  bit clk;
  logic rst_n = 1'b0;
  logic rst_x;
  logic [7:0] q[4];
  logic [7:0] r[2];
  logic [7:0] n;
  for (genvar i = 0; i < 4; i++) begin : g
    if (i % 2 == 0) begin : even
      stage #(i) u (.clk(clk), .rst_n(rst_n), .d(q[(i + 3) % 4]), .q(q[i]));
    end else begin : odd
      stage #(i) u (.clk(clk), .rst_n(rst_n), .d(q[(i + 3) % 4]), .q(q[i]));
    end
  end
  stage #(10) x0 (.clk(clk), .rst_n(rst_x), .d(r[1]), .q(r[0]));
  stage #(11) x1 (.clk(clk), .rst_n(rst_x), .d(r[0]), .q(r[1]));
  stage #(12) x2 (.clk(~clk), .rst_n(rst_x), .d(r[0]), .q(n));
  mid m0 (.clk(clk), .d(q[0]));
  mid m1 (.clk(clk), .d(q[1]));

  task automatic show;
    $display("%0t q %0d %0d %0d %0d r %0d %0d n %0d seen %0d %0d", $time, q[0], q[1], q[2],
             q[3], r[0], r[1], n, m0.l.seen, m1.l.seen);
    $display("%0t resets %0d %0d %0d %0d %0d %0d %0d clocks %0d %0d %0d %0d %0d %0d %0d wakes %0d %0d",
             $time, g[0].even.u.resets, g[1].odd.u.resets, g[2].even.u.resets,
             g[3].odd.u.resets, x0.resets, x1.resets, x2.resets, g[0].even.u.clocks,
             g[1].odd.u.clocks, g[2].even.u.clocks, g[3].odd.u.clocks, x0.clocks, x1.clocks,
             x2.clocks, m0.l.wakes, m1.l.wakes);
  endtask

  task automatic tick;
    #1 clk = 1;
    #1 show();
    clk = 0;
  endtask

  initial begin
    #1 show();
    #1 rst_x = 1'b0;
    #1 show();
    rst_n = 1'b1;
    rst_x = 1'b1;
    repeat (3) tick();
    #1 rst_n = 1'b0;
    #1 show();
    rst_n = 1'b1;
    repeat (2) tick();
    $finish;
  end
endmodule
