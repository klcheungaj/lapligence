`timescale 1ns/1ps
// Sampled reads under default and global clocking: assertions clocked by the
// default clocking block, global clocking past and future sampled value
// functions, and a procedural history function on the default clock.
module tb;
  logic clk = 1'b0;
  logic [7:0] cnt = 8'd0;
  logic [7:0] lag = 8'd0;
  logic [3:0] slow = 4'd0;
  logic [7:0] unread = 8'd0;
  int def_pass = 0, def_fail = 0, defseq_fail = 0, gpast_pass = 0, gpast_fail = 0;
  int fut_pass = 0, fut_fail = 0, rise_hits = 0, steady_hits = 0;
  int grose_hits = 0, proc_hits = 0;

  default clocking cb @(posedge clk); endclocking
  global clocking gclk @(posedge clk); endclocking

  always #5 clk = ~clk;

  always @(posedge clk) begin
    cnt <= cnt + 8'd1;
    lag <= cnt;
    if (cnt[1:0] == 2'd3) slow <= slow + 4'd1;
    unread <= unread ^ cnt;
  end

  a_def: assert property (lag == cnt - 8'd1 || cnt == 8'd0) def_pass++; else def_fail++;
  // Only failures are counted: a vacuous success runs the pass statement in
  // llg (20.12) and not in every simulator.
  a_defseq: assert property (cnt[0] |-> ##1 !cnt[0]) else defseq_fail++;
  a_gpast: assert property ($past_gclk(cnt) == lag) gpast_pass++; else gpast_fail++;
  a_fut: assert property ($future_gclk(cnt) == cnt + 8'd1) fut_pass++; else fut_fail++;
  c_rise: cover property ($rising_gclk(slow[0])) rise_hits++;
  c_steady: cover property ($steady_gclk(slow)) steady_hits++;
  c_grose: cover property ($rose_gclk(cnt[2])) grose_hits++;

  always @(posedge clk) if ($changed(slow, @(posedge clk))) proc_hits++;

  initial begin
    #203;
    $display("def %0d/%0d defseq fail %0d gpast %0d/%0d fut %0d/%0d", def_pass, def_fail, defseq_fail, gpast_pass, gpast_fail, fut_pass, fut_fail);
    $display("rise %0d steady %0d grose %0d proc %0d slow %0d unread %0d", rise_hits, steady_hits, grose_hits, proc_hits, slow, unread);
    $finish;
  end
endmodule
