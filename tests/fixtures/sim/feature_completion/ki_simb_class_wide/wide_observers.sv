`timescale 1ns/1ps
// Wide variables and nets under observation: a forced variable taking
// whole and selected stores, a monitored one, and nets whose ports read
// slices of one wide bus.
module slice_reader #(parameter int W = 80) (input wire [W-1:0] in, output wire [W-1:0] out);
  assign out = ~in;
endmodule

module tb;
  logic [199:0] v, m;
  logic [7:0] k;
  wire [319:0] bus;
  logic [79:0] lo, hi;
  wire [79:0] lo_n, hi_n;
  wire [159:0] mid;
  // A port reading two wide nets at once.
  wire [99:0] p, q;
  wire [199:0] pq_n;
  logic [99:0] pv, qv;
  assign p = pv;
  assign q = qv;
  slice_reader #(200) r2 (.in({p, q}), .out(pq_n));
  assign bus = {hi, 160'h0, lo};
  slice_reader #(80) r0 (.in(bus[79:0]), .out(lo_n));
  slice_reader #(80) r1 (.in(bus[319:240]), .out(hi_n));
  assign mid = {bus[239:160], bus[79:0]};

  initial $monitor("%0t monitor m=%h", $time, m);

  initial begin
    k = 8'd2;
    v = {200{1'b0}};
    m = {200{1'b1}};
    lo = 80'h1234_5678_9abc_def0_1357;
    hi = 80'hfedc_ba98_7654_3210_2468;
    pv = {25{4'h3}};
    qv = {25{4'hc}};
    #1 $display("%0t start v=%h bus=%h", $time, v, bus);
    $display("%0t nets lo_n=%h hi_n=%h mid=%h", $time, lo_n, hi_n, mid);
    // A forced variable keeps the forced value under whole and selected
    // stores, and keeps it after the release until the next store.
    force v = {50{4'h5}};
    #1 $display("%0t forced v=%h", $time, v);
    v = {200{1'b1}};
    #1 $display("%0t whole store v=%h", $time, v);
    v[150 +: 32] = 32'hdead_beef;
    v[k*20 +: 30] = 30'h0;
    #1 $display("%0t selected stores v=%h", $time, v);
    release v;
    #1 $display("%0t released v=%h", $time, v);
    v[k*20 +: 30] = 30'h1234_5678;
    v[190 +: 20] = 20'hfffff;
    #1 $display("%0t after release v=%h", $time, v);
    // Selected stores into the monitored variable, X and Z in and out.
    m[0 +: 64] = 64'h0;
    #1 m[100 +: 8] = 8'bx01z_10x1;
    #1 m[k*50 +: 64] = 64'h0123_4567_89ab_cdef;
    #1 m[100 +: 8] = 8'h00;
    #1 m[199 -: 4] = 4'h0;
    // One slice of the bus changes at a time; the other port keeps its value.
    #1 lo = 80'h0;
    #1 $display("%0t nets lo_n=%h hi_n=%h mid=%h", $time, lo_n, hi_n, mid);
    hi[40] = 1'bz;
    #1 $display("%0t nets lo_n=%h hi_n=%h mid=%h", $time, lo_n, hi_n, mid);
    hi[40] = 1'b0; lo[79] = 1'bx;
    #1 $display("%0t nets lo_n=%h hi_n=%h mid=%h", $time, lo_n, hi_n, mid);
    lo = 80'hffff_ffff_ffff_ffff_ffff;
    #1 $display("%0t nets lo_n=%h hi_n=%h mid=%h", $time, lo_n, hi_n, mid);
    $display("%0t pair pq_n=%h", $time, pq_n);
    pv[99] = 1'bx;
    #1 $display("%0t pair pq_n=%h", $time, pq_n);
    qv = 100'h0;
    #1 $display("%0t pair pq_n=%h", $time, pq_n);
    pv[99] = 1'b0; qv[0] = 1'bz;
    #1 $display("%0t pair pq_n=%h", $time, pq_n);
    $finish;
  end
endmodule
