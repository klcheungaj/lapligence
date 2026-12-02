`timescale 1ns / 1ps
// The disable condition is evaluated with current values when an attempt is
// evaluated in the Observed region (IEEE 1800-2009 16.6, 16.13, 16.5;
// decision SB-D1): a reset released or set by a nonblocking or blocking
// assignment at the attempt's clock edge counts with its new value. Also a
// pulse between edges, `default disable iff` (16.16), sampled value
// functions with an explicit clock (16.9.3), and a cover behind a port whose
// reset a blocking write releases at the cover's edge. See readme.md.
module chk (input logic clk, input logic [7:0] a, input logic r);
  default disable iff (r);
  p_e : assert property (@(posedge clk) a != 8'd8) else $display("%0t p_e fail a=%0d", $time, a);
endmodule
module cchk (input logic clk, input logic r, input logic [7:0] a);
  c_h : cover property (@(posedge clk) disable iff (r) a == 8'd5)
    $display("%0t c_h hit a=%0d", $time, a);
endmodule
module tb;
  logic clk = 1'b0;
  logic [7:0] a = 8'd0;
  logic r_a = 1'b0;
  logic r_b = 1'b0;
  logic r_c = 1'b0;
  logic r_d = 1'b1;
  logic r_e = 1'b0;
  logic r_f = 1'b0;
  logic r_g = 1'b0;
  logic r_h = 1'b1;

  always #5 clk = ~clk;
  always @(posedge clk) a <= a + 8'd1;
  always @(posedge clk) begin
    if (a == 8'd3) r_a <= 1'b1;
    if (a == 8'd4) r_a <= 1'b0;
    if (a == 8'd5) r_b <= 1'b1;
    if (a == 8'd6) r_b <= 1'b0;
    if (a == 8'd7) r_e <= 1'b1;
    if (a == 8'd8) r_e <= 1'b0;
    if (a == 8'd2) r_f <= 1'b1;
    if (a == 8'd8) r_g <= 1'b1;
  end
  always @(posedge clk) if (a == 8'd7) r_d = 1'b0;
  initial begin
    #70 r_c = 1'b1;
    #2 r_c = 1'b0;
  end

  chk u (clk, a, r_e);
  cchk uh (clk, r_h, a);
  initial begin
    repeat (6) @(posedge clk);
    r_h = 1'b0;
  end
  p_a : assert property (@(posedge clk) disable iff (r_a) a != 8'd4)
    else $display("%0t p_a fail a=%0d", $time, a);
  p_b : assert property (@(posedge clk) disable iff (r_b) a != 8'd5)
    else $display("%0t p_b fail a=%0d", $time, a);
  p_c : assert property (@(posedge clk) disable iff (r_c) a == 8'd6 |=> a == 8'd99)
    else $display("%0t p_c fail a=%0d", $time, a);
  p_c2 : assert property (@(posedge clk) disable iff (r_c) a == 8'd5 |=> a == 8'd99)
    else $display("%0t p_c2 fail a=%0d", $time, a);
  p_d : assert property (@(posedge clk) disable iff (r_d) a != 8'd7)
    else $display("%0t p_d fail a=%0d", $time, a);
  p_d2 : assert property (@(posedge clk) disable iff (r_d) a != 8'd6)
    else $display("%0t p_d2 fail a=%0d", $time, a);
  p_f : assert property (@(posedge clk) disable iff ($rose(r_f, @(posedge clk))) a != 8'd3)
    else $display("%0t p_f fail a=%0d", $time, a);
  p_f2 : assert property (@(posedge clk) disable iff ($rose(r_f, @(posedge clk))) a != 8'd2)
    else $display("%0t p_f2 fail a=%0d", $time, a);
  p_g : assert property (@(posedge clk) disable iff (r_g || $rose(r_g, @(posedge clk))) a != 8'd9)
    else $display("%0t p_g fail a=%0d", $time, a);
  p_e2 : assert property (@(posedge clk) disable iff (r_e) a != 8'd7)
    else $display("%0t p_e2 fail a=%0d", $time, a);

  initial begin
    repeat (11) @(negedge clk);
    $display("done");
    $finish;
  end
endmodule
