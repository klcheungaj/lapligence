// The initializer of a static real array declared in a function or a
// procedural block runs once, before any process, and the array keeps its
// value between calls (IEEE 1800-2009 6.21, 10.5). The function's
// initializer was dropped, so the array started at 0.0. See readme.md.
`timescale 1ns/1ps
module tb;
  function real bump(int i);
    static real sa[3] = '{1.0, 2.0, 3.0};
    sa[i] += 10.0;
    return sa[i];
  endfunction
  initial begin
    $display("%f", bump(1));
    $display("%f", bump(1));
    $display("%f", bump(2));
  end
  initial begin : blk
    static shortreal sb[2] = '{0.5, 1.5};
    #1 $display("sb=%f %f", sb[0], sb[1]);
  end
endmodule
