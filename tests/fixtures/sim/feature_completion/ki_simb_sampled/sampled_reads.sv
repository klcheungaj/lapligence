`timescale 1ns/1ps
// Sampled reads of concurrent assertions and of procedural sampled value
// functions: operands, sequences, disable iff, history functions, a real,
// function bodies reading signals no assertion names, and storage no sampled
// context reads.
module tb;
  logic clk = 1'b0;
  logic rst = 1'b1;
  logic [7:0] cnt = 8'd0;
  logic [7:0] lag = 8'd0;
  logic [7:0] hidden = 8'h5a;
  logic [7:0] unread = 8'd0;
  real level = 0.0;
  real prev_level = -0.5;
  int eq_pass = 0, eq_fail = 0, past_pass = 0, past_fail = 0;
  int seq_fail = 0, odd_fail = 0, body_pass = 0, body_fail = 0;
  int sbody_pass = 0, sbody_fail = 0, rose_hits = 0, fell_hits = 0;
  int stable_hits = 0, changed_hits = 0, real_pass = 0, real_fail = 0;
  int proc_rose = 0, proc_past = 0, mix_pass = 0, mix_fail = 0;

  always #5 clk = ~clk;

  always @(posedge clk) begin
    cnt <= cnt + 8'd1;
    lag <= cnt;
    hidden <= cnt ^ 8'h5a;
    unread <= unread + 8'd3;
    level <= level + 0.5;
    prev_level <= level;
  end

  // The body reads `hidden`, which no assertion names.
  function automatic logic [7:0] peek(input logic [7:0] k);
    return hidden ^ k;
  endfunction

  a_eq: assert property (@(posedge clk) disable iff (rst) lag == cnt - 8'd1)
    eq_pass++; else eq_fail++;
  a_past: assert property (@(posedge clk) disable iff (rst) $past(cnt) == lag)
    past_pass++; else past_fail++;
  // Only failures are counted: a vacuous success runs the pass statement in
  // llg (20.12) and not in every simulator.
  a_seq: assert property (@(posedge clk) disable iff (rst) cnt[0] |-> ##1 !cnt[0] ##1 cnt[0])
    else seq_fail++;
  a_odd: assert property (@(posedge clk) disable iff (rst) cnt[1] |-> ##1 !cnt[1])
    else odd_fail++;
  // A call outside a sampled value function reads current values in its body.
  a_body: assert property (@(posedge clk) disable iff (rst) peek(8'h00) == (cnt ^ 8'h5a))
    body_pass++; else body_fail++;
  // In a sampled value function argument it reads sampled values.
  a_sbody: assert property (@(posedge clk) disable iff (rst) $past(peek(cnt)) == $past(hidden ^ cnt))
    sbody_pass++; else sbody_fail++;
  a_real: assert property (@(posedge clk) disable iff (rst) level == prev_level + 0.5)
    real_pass++; else real_fail++;
  a_mix: assert property (@(posedge clk) disable iff (rst) cnt[1:0] != 2'd3 || lag[2])
    mix_pass++; else mix_fail++;
  c_rose: cover property (@(posedge clk) $rose(cnt[1])) rose_hits++;
  c_fell: cover property (@(posedge clk) $fell(cnt[2])) fell_hits++;
  c_stable: cover property (@(posedge clk) $stable(cnt[3])) stable_hits++;
  c_changed: cover property (@(posedge clk) $changed(cnt[1:0])) changed_hits++;

  always @(posedge clk) begin
    if ($rose(cnt[0], @(posedge clk))) proc_rose++;
    if ($past(cnt, 1, 1'b1, @(posedge clk)) == lag) proc_past++;
  end

  initial begin
    #12 rst = 1'b0;
    #31;
    $display("t=%0t sampled cnt=%0d lag=%0d level=%0.1f now cnt=%0d", $time, $sampled(cnt), $sampled(lag), $sampled(level), cnt);
    @(posedge clk);
    $display("t=%0t at edge sampled cnt=%0d now cnt=%0d peek=%0d", $time, $sampled(cnt), cnt, $sampled(peek(cnt)));
    #200;
    $display("eq %0d/%0d past %0d/%0d seq fail %0d odd fail %0d", eq_pass, eq_fail, past_pass, past_fail, seq_fail, odd_fail);
    $display("body %0d/%0d sbody %0d/%0d real %0d/%0d", body_pass, body_fail, sbody_pass, sbody_fail, real_pass, real_fail);
    $display("rose %0d fell %0d stable %0d changed %0d", rose_hits, fell_hits, stable_hits, changed_hits);
    $display("mix %0d/%0d proc rose %0d past %0d unread %0d", mix_pass, mix_fail, proc_rose, proc_past, unread);
    $finish;
  end
endmodule
