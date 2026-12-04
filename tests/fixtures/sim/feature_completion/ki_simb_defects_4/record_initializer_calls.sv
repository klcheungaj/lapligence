// Static unpacked structures with real members (and a string member)
// initialized by patterns whose members call functions: in a module, in a
// package and in a generate block. A function call in a variable
// initializer runs once, before any process, in declaration order (IEEE
// 1800-2009 6.8, 6.21, 10.5); a later declaration reads an earlier one.
// The call made the module's initializer fail to lower. See readme.md.
`timescale 1ns/1ps
package pkg;
  function automatic real half(int v);
    return v / 2.0;
  endfunction
  typedef struct { int a; real r; } pr_t;
  pr_t pr = '{a: 7, r: half(5)};
endpackage

module tb;
  import pkg::*;
  function automatic int dbl(int v);
    $display("dbl(%0d)", v);
    return 2 * v;
  endfunction
  typedef struct { int a; real r; string s; } us_t;
  us_t us = '{a: dbl(2), r: 1.25, s: "one"};
  us_t later = '{a: us.a + 1, r: half(us.a), s: "two"};
  for (genvar G = 1; G < 3; G++) begin : gen
    us_t g = '{a: G * 10, r: half(G), s: "gen"};
  end
  initial begin
    $display("us=%0d %f %s", us.a, us.r, us.s);
    $display("later=%0d %f %s", later.a, later.r, later.s);
    $display("pr=%0d %f", pr.a, pr.r);
    $display("gen=%0d %f %0d %f", gen[1].g.a, gen[1].g.r, gen[2].g.a, gen[2].g.r);
    $finish;
  end
endmodule
