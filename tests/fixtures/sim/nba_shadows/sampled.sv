// Sampled values, assertions and a derived clock on variables with
// nonblocking shadows. Assertions sample in the Preponed region (16.5.1),
// before any nonblocking update of the time step.
`timescale 1ns / 1ns
module tb;
  logic clk = 0;
  logic [3:0] cnt = 4'd0;
  logic slow = 1'b0;
  logic [3:0] slow_cnt = 4'd0;

  always @(posedge clk) begin
    cnt <= cnt + 4'd1;
    if (cnt[0]) slow <= ~slow;
  end
  always @(posedge slow) slow_cnt <= slow_cnt + 4'd1;

  always @(posedge clk)
    $display("%0t clk: cnt=%0d sampled=%0d slow=%0d", $time, cnt, $sampled(cnt), slow);

  a_step: assert property (@(posedge clk) cnt != 4'd15 |=> cnt == $past(cnt) + 4'd1)
    else $display("%0t a_step failed", $time);
  a_rose: assert property (@(posedge clk) $rose(cnt[1]) |-> cnt[1:0] == 2'b10)
    else $display("%0t a_rose failed", $time);
  c_rose: cover property (@(posedge clk) $rose(cnt[1]))
    $display("%0t c_rose covered: cnt=%0d", $time, $sampled(cnt));
  a_slow: assert property (@(posedge slow) ##1 slow_cnt == $past(slow_cnt) + 4'd1)
    $display("%0t a_slow passed: slow_cnt=%0d", $time, $sampled(slow_cnt));
  c_fell: cover property (@(posedge clk) $fell(slow))
    $display("%0t c_fell covered", $time);

  initial begin
    repeat (8) begin
      #5 clk = 1;
      #5 clk = 0;
    end
    $display("%0t final: cnt=%0d slow=%0d slow_cnt=%0d", $time, cnt, slow, slow_cnt);
    $finish;
  end
endmodule
