// Two hundred concurrent assertions on two clocks of different rates,
// registered alternately, plus one on the other edge and one on any edge.
// Each assertion is evaluated only at its own clock's ticks (IEEE 1800-2009
// 16.5): the fast clock ticks three times as often as the slow one, and both
// tick together every slow posedge. A disable iff pulse between slow ticks
// disables the attempts in flight (16.13). The cover counts the edges of
// either direction with the sampled reset low.
module tb;
  timeunit 1ns;
  timeprecision 1ns;
  localparam int N = 100;
  logic fast = 0, slow = 0, rst = 1'b1;
  logic [N-1:0] f_ok = '1, s_ok = '1;
  int f_fail[N], s_fail[N], f_at[N], s_at[N];
  int f_total = 0, s_total = 0, f_sum = 0, s_sum = 0, neg_fail = 0, any_count = 0;

  always #1 fast = ~fast;
  always #3 slow = ~slow;

  for (genvar i = 0; i < N; i++) begin : g
    a_f: assert property (@(posedge fast) disable iff (rst) f_ok[i])
    else begin
      f_fail[i]++;
      f_at[i] += int'($time);
    end
    a_s: assert property (@(posedge slow) disable iff (rst) s_ok[i] |-> ##2 s_ok[(i + 1) % N])
    else begin
      s_fail[i]++;
      s_at[i] += int'($time);
    end
  end

  a_n: assert property (@(negedge slow) f_ok[5]) else neg_fail++;
  c_any: cover property (@(fast) !rst) any_count++;

  initial begin
    #4 rst = 1'b0;
    #2 f_ok[3] = 1'b0;
    f_ok[77] = 1'b0;
    #2 f_ok = '1;
    #2 s_ok[20] = 1'b0;
    f_ok[5] = 1'b0;
    #4 f_ok[5] = 1'b1;
    #8 s_ok[20] = 1'b1;
    #2 rst = 1'b1;
    #2 rst = 1'b0;
    #4 s_ok[50] = 1'b0;
    #4 s_ok[50] = 1'b1;
    #6 s_ok[60] = 1'b0;
    #4 f_ok[0] = 1'b0;
    f_ok[99] = 1'b0;
    #2 f_ok = '1;
    s_ok[60] = 1'b1;
    #12;
    for (int i = 0; i < N; i++) begin
      f_total += f_fail[i];
      s_total += s_fail[i];
      f_sum += f_at[i] * (i + 1);
      s_sum += s_at[i] * (i + 1);
    end
    $display("fast fails %0d sum %0d", f_total, f_sum);
    for (int i = 0; i < N; i++) if (f_fail[i] != 0) $display("fast %0d x%0d", i, f_fail[i]);
    $display("slow fails %0d sum %0d", s_total, s_sum);
    for (int i = 0; i < N; i++) if (s_fail[i] != 0) $display("slow %0d x%0d", i, s_fail[i]);
    $display("neg %0d any %0d", neg_fail, any_count);
    $finish;
  end
endmodule
