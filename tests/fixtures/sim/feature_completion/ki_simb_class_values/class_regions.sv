`timescale 1ns / 1ps
// Narrow stores into function locals while $strobe and $monitor evaluate
// their arguments in the Postponed region, and narrow stores into a
// process's locals while assertions with an asynchronous abort are
// active. See readme.md.
module tb;
  logic clk = 1'b0;
  logic [7:0] a = 8'd0;
  logic [7:0] b = 8'd0;
  logic rst = 1'b0;

  always #5 clk = ~clk;

  function automatic logic [8:0] folded(input logic [7:0] v);
    logic [8:0] t;
    logic signed [4:0] s;
    t = {1'b0, v} + 9'd3;
    s = $signed(v[4:0]) >>> 1;
    t = t ^ $unsigned(9'(s));
    return t;
  endfunction

  always @(posedge clk) begin
    a <= a + 8'd1;
    $strobe("%0t strobe a=%0d folded=%0d", $time, a, folded(a));
  end

  always @(negedge clk) b <= a;

  initial $monitor("%0t monitor b=%0d folded=%b", $time, b, folded(b));

  p_b : assert property (@(posedge clk) disable iff (rst) (a == 8'd2 || a == 8'd5) |-> ##2 a == 8'd99)
    else $display("%0t p_b fail a=%0d", $time, a);

  initial begin
    #26 rst = 1'b1;
    #3 rst = 1'b0;
  end

  initial begin : churn
    logic [5:0] k;
    logic signed [6:0] m;
    k = 6'd0;
    m = 7'sd0;
    repeat (80) begin
      #1 k = k + 6'd5;
      m = m - 7'sd3;
      if (k[4:0] == 5'd3) $display("%0t churn k=%0d m=%0d", $time, k, m);
    end
  end

  initial #100 $finish;
endmodule
