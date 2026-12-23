// A whole-array pattern without a default: key replaces the entries of an
// associative array and keeps its default (IEEE 1800-2009 7.9.11).
`timescale 1ns/1ns
module tb;
  typedef logic [7:0] dq_t[$];
  typedef int ia_t[int];
  class C;
    int m[int];
  endclass
  typedef struct { int k; int m[string]; } rec_t;
  int a[int];
  logic [64:0] w[int];
  real r[int];
  string s[string];
  logic [7:0] dq[int][$];
  int na[int][int];
  int sa[string][int];
  int fa[2][int];
  C c;
  rec_t rr;
  initial begin
    a = '{default: 7};
    a = '{1: 10, 2: 20};
    $display("a: num=%0d a[1]=%0d a[3]=%0d", a.num(), a[1], a[3]);
    a = '{5: 50, default: 9};
    a = '{6: 60};
    $display("a: num=%0d a[6]=%0d a[5]=%0d", a.num(), a[6], a[5]);
    a.delete();
    $display("a: deleted num=%0d a[3]=%0d", a.num(), a[3]);
    w = '{default: 65'h1_0000_0000_0000_0003};
    w = '{0: 65'h5};
    $display("w: num=%0d w[0]=%h w[9]=%h", w.num(), w[0], w[9]);
    r = '{default: 2.5};
    r = '{1: 1.5};
    $display("r: num=%0d r[1]=%f r[7]=%f", r.num(), r[1], r[7]);
    s = '{default: "dflt"};
    s = '{"k": "v"};
    $display("s: num=%0d s[k]=%s s[z]=%s", s.num(), s["k"], s["z"]);
    dq = '{default: dq_t'{8'h11, 8'h22}};
    dq = '{1: '{8'h1}};
    $display("dq: num=%0d dq[1].size=%0d dq[4].size=%0d dq[4][1]=%h", dq.num(), dq[1].size(), dq[4].size(), dq[4][1]);
    na = '{default: ia_t'{default: 5}};
    na = '{1: '{2: 20}};
    $display("na: num=%0d na[1][2]=%0d na[1][3]=%0d na[8][3]=%0d", na.num(), na[1][2], na[1][3], na[8][3]);
    na[1] = '{default: 6};
    na[1] = '{4: 40};
    $display("na[1]: num=%0d na[1][4]=%0d na[1][3]=%0d", na[1].num(), na[1][4], na[1][3]);
    sa["x"] = '{default: 3};
    sa["x"] = '{1: 1};
    $display("sa[x]: num=%0d sa[x][1]=%0d sa[x][2]=%0d", sa["x"].num(), sa["x"][1], sa["x"][2]);
    fa[1] = '{default: 4};
    fa[1] = '{0: 0};
    $display("fa[1]: num=%0d fa[1][0]=%0d fa[1][9]=%0d", fa[1].num(), fa[1][0], fa[1][9]);
    c = new;
    c.m = '{default: 8};
    c.m = '{1: 1};
    $display("c.m: num=%0d c.m[2]=%0d", c.m.num(), c.m[2]);
    rr.m = '{default: 12};
    rr.m = '{"a": 1};
    $display("rr.m: num=%0d rr.m[b]=%0d", rr.m.num(), rr.m["b"]);
    $finish;
  end
endmodule
