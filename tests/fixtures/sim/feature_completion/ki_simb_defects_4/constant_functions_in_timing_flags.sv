// The event_based and remain_active flags of $timeskew and $fullskew are
// constant expressions (IEEE 1800-2009 31.4.2, 31.4.3, Syntax 31-11/31-12):
// here constant system function calls ($clog2, $bits, $countones, $rtoi,
// $size, $left), which the frontend folds as it folds the limits. Each
// checked module counts its notifier changes and keeps the time of the last
// one; the waveforms are those of Figure 31-1 (event_based off: one
// violation at 150; event_based and remain_active on: a violation at each
// data edge). See readme.md.
`timescale 1ns/1ns
module tsk_eb_ra(input CP, input CPN, input MODE);
  reg n;
  integer count = 0;
  time last = 0;
  initial forever @(n) begin count = count + 1; last = $time; end
  specify
    $timeskew(posedge CP &&& MODE, negedge CPN, 50, n, $clog2(2), $countones(4'b0100));
  endspecify
endmodule
module tsk_off(input CP, input CPN, input MODE);
  reg n;
  integer count = 0;
  time last = 0;
  initial forever @(n) begin count = count + 1; last = $time; end
  specify
    $timeskew(posedge CP &&& MODE, negedge CPN, 50, n, $clog2(1), $rtoi(0.75));
  endspecify
endmodule
module fsk_eb(input CP, input CPN, input MODE);
  reg n;
  integer count = 0;
  time last = 0;
  logic [3:0] arr [2:5];
  initial forever @(n) begin count = count + 1; last = $time; end
  specify
    $fullskew(posedge CP &&& MODE, negedge CPN, 50, 70, n, $bits(1'b1), $size(arr) - 4);
  endspecify
endmodule
module fsk_ra(input CP, input CPN, input MODE);
  reg n;
  integer count = 0;
  time last = 0;
  logic [3:0] arr [2:5];
  initial forever @(n) begin count = count + 1; last = $time; end
  specify
    $fullskew(posedge CP &&& MODE, negedge CPN, 50, 70, n, $left(arr) - 2, $rtoi(1.5));
  endspecify
endmodule
module tb;
  // Figure 31-1: A=100, B=150, C=160, D=170, E=180, F=200 (MODE 0), G..J=210..240.
  reg w1_MODE, w1_CP, w1_CPN;
  initial begin
    w1_MODE = 1'b1;
    w1_CP = 1'b0;
    w1_CPN = 1'b1;
    #100 w1_CP = 1'b1;
    #20 w1_CP = 1'b0;
    #40 w1_CPN = 1'b0;
    #5 w1_CPN = 1'b1;
    #5 w1_CPN = 1'b0;
    #5 w1_CPN = 1'b1;
    #5 w1_CPN = 1'b0;
    #5 w1_CPN = 1'b1;
    #5 w1_MODE = 1'b0;
    #10 w1_CP = 1'b1;
    #10 w1_CPN = 1'b0;
    #5 w1_CPN = 1'b1;
    #5 w1_CPN = 1'b0;
    #5 w1_CPN = 1'b1;
    #5 w1_CPN = 1'b0;
    #5 w1_CPN = 1'b1;
    #5 w1_CPN = 1'b0;
  end
  tsk_off i1a(w1_CP, w1_CPN, w1_MODE);
  tsk_eb_ra i1d(w1_CP, w1_CPN, w1_MODE);
  // $fullskew: CP 100, CPN 130 (within 50), CPN 200, CP 300 (100 > 70), CPN 330.
  reg f1_MODE, f1_CP, f1_CPN;
  initial begin
    f1_MODE = 1'b1;
    f1_CP = 1'b0;
    f1_CPN = 1'b1;
    #100 f1_CP = 1'b1;
    #10 f1_CP = 1'b0;
    #20 f1_CPN = 1'b0;
    #10 f1_CPN = 1'b1;
    #60 f1_CPN = 1'b0;
    #10 f1_CPN = 1'b1;
    #90 f1_CP = 1'b1;
    #10 f1_CP = 1'b0;
    #20 f1_CPN = 1'b0;
    #10 f1_CPN = 1'b1;
  end
  fsk_eb f1c(f1_CP, f1_CPN, f1_MODE);
  fsk_ra f1b(f1_CP, f1_CPN, f1_MODE);
  initial begin
    #400;
    $display("i1a %0d@%0d i1d %0d@%0d", i1a.count, i1a.last, i1d.count, i1d.last);
    $display("f1c %0d@%0d f1b %0d@%0d", f1c.count, f1c.last, f1b.count, f1b.last);
    $finish;
  end
endmodule
