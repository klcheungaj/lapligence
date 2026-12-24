// Selects inside the containers of a record variable's fixed member arrays
// (`r.m[0][k]` on `int m[2][int]`, `r.q[1][0]` on `int q[2][$]`): reads,
// writes, compound writes and `$` in a module record, a nested record
// member, a two-dimensional member array and a subroutine's local record
// (see the readme).
`timescale 1ns/1ns
module tb;
  typedef struct { int a; int m[2][int]; int q[2][$]; string s[2][string]; } r_t;
  typedef struct { int b; r_t n; int d[2][2][$]; } o_t;
  r_t r;
  o_t o;
  int k, x;
  function automatic int lf(int v);
    r_t l;
    l.m[1][v] = v + 1;
    l.q[0].push_back(v);
    l.q[0][0] = l.q[0][0] * 2;
    return l.m[1][v] + l.q[0][0];
  endfunction
  initial begin
    k = 4;
    r.m[0][k] = 1;
    r.m[1][7] = 2;
    r.m[0][k] += 5;
    r.q[1].push_back(5);
    r.q[1][0] = 6;
    r.q[1][1] = 8;
    r.s[0]["x"] = "y";
    x = r.q[1][$];
    $display("a %0d %0d %0d %0d %0d", r.m[0][k], r.m[1][7], r.m[0].num(), r.q[1][0], x);
    $display("b %s %0d %0d %0d", r.s[0]["x"], r.s[0].exists("x"), r.q[1].size(), r.m[1][3]);
    o.n.m[1][k] = 11;
    o.n.q[0].push_back(12);
    o.d[1][0].push_back(13);
    o.d[1][0][0] += 1;
    $display("c %0d %0d %0d %0d", o.n.m[1][k], o.n.q[0][0], o.d[1][0][0], o.d[0][1].size());
    $display("d %0d", lf(3));
    $finish;
  end
endmodule
