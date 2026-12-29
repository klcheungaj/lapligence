`timescale 1ns/1ns
// simb-change-narrow: narrow signals that change twice in one time step,
// across turns and within one turn, and change back within a turn; edge,
// change and member readers of each (readme.md).
module tb;
  bit clk;
  logic l;
  bit [7:0] s, s2, s3;
  bit [7:0] t2, t3;
  bit [3:0] v;
  bit w;
  int pos_s, neg_s, pos_l, neg_l, any_t2, any_s3, any_t3, pos_w, ticks, n_clk;
  // Members reading the narrow signals.
  assign t2 = s2 + 8'd1;
  assign t3 = s3 + 8'd1;
  assign w = v[0] & clk;
  always #5 clk = ~clk;
  always @(posedge clk) ticks <= ticks + 1;
  always @(posedge clk) if ($time > 0) n_clk++;
  always @(posedge s[0]) if ($time > 0) pos_s++;
  always @(negedge s[0]) if ($time > 0) neg_s++;
  always @(posedge l) if ($time > 0) pos_l++;
  always @(negedge l) if ($time > 0) neg_l++;
  always @(t2) if ($time > 0) any_t2++;
  always @(s3) if ($time > 0) any_s3++;
  always @(t3) if ($time > 0) any_t3++;
  always @(posedge w) if ($time > 0) pos_w++;
  // Changed again in the step by a process the first change woke.
  always @(posedge s[0]) if ($time > 0) s = 8'd0;
  initial begin
    l = 0;
    #1 s = 8'd1;
    #1 $display("%0t pos_s=%0d neg_s=%0d s=%0d", $time, pos_s, neg_s, s);
    // 0 -> x -> 1 in one turn: one posedge, no negedge.
    l = 1'bx; l = 1;
    #1 $display("%0t pos_l=%0d neg_l=%0d", $time, pos_l, neg_l);
    // Changed back within the turn, read only by a member.
    s2 = 8'd5; s2 = 8'd0;
    #1 $display("%0t t2=%0d any_t2=%0d", $time, t2, any_t2);
    // Changed twice within the turn: one change of s3 and of t3.
    s3 = 8'd5; s3 = 8'd7;
    #1 $display("%0t t3=%0d any_t3=%0d any_s3=%0d", $time, t3, any_t3, any_s3);
    // A member's narrow output with an edge waiter.
    v = 4'd1;
    #11 v = 4'd2;
    #10 v = 4'd3;
    #10 $display("%0t pos_w=%0d ticks=%0d n_clk=%0d", $time, pos_w, ticks, n_clk);
    $finish;
  end
endmodule
