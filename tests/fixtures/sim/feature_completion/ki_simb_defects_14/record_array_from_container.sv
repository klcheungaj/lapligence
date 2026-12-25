// A fixed unpacked array of records takes a dynamic array or queue of
// records of its element type element for element (SV 7.6), both for
// records of integral members and for records with a queue member, as a
// module variable, a class property and an automatic variable; a record
// element compares with an array cell (SV 11.4.5).
`timescale 1ns/1ns
module tb;
  typedef struct { logic [3:0] n; } in_t;
  typedef struct { int a; byte signed b; logic [5:0] c; in_t i; } p_t;
  typedef struct { int q[$]; int v; } e_t;
  p_t arr[3];
  p_t two[2];
  p_t d[];
  p_t q[$];
  e_t earr[2];
  e_t ed[];
  e_t eq[$];
  e_t one;
  int k;
  int dq[$];
  class C;
    p_t pa[2];
    int g[3];
    e_t ea[2];
    p_t p;
  endclass
  C h;
  task automatic t();
    p_t la[2];
    e_t le[2];
    la = q;
    le = eq;
    $display("6 %0d %0d %0d %p", la[0].a, la[1].b, la[1].i.n, le);
  endtask
  initial begin
    d = new[3];
    foreach (d[i]) begin
      d[i].a = i + 1;
      d[i].b = 8'(-i - 2);
      d[i].c = 6'(10 * unsigned'(i));
      d[i].i.n = 4'(unsigned'(i) + 5);
    end
    d[2].c = 6'bx1z0x1;
    arr = d;
    foreach (arr[i])
      $display("1 %0d %0d %0d %b %h", i, arr[i].a, arr[i].b, arr[i].c, arr[i].i.n);
    q.push_back(d[2]);
    q.push_back(d[0]);
    two = q;
    $display("2 %0d %0d %b", two[0].a, two[1].a, two[0].c);
    two[0].a = 77;
    $display("2 %0d %0d", two[0].a, q[0].a);
    two[1] = q[0];
    h = new;
    h.p = q[1];
    $display("2 %0d %0d %0d %0d", two[1].a, two[1].b, h.p.a, h.p.b);
    d[1].a = -5;
    k = 1;
    arr[0] = d[k];
    arr = d;
    $display("3 %0d %0d %b %b", arr[1] == d[1], d[0] != arr[1], arr[2] == d[2], arr[2] === d[2]);
    $display("3 %0d", arr[0] == d[k - 1]);
    ed = new[2];
    ed[0].q.push_back(4);
    ed[0].q.push_back(5);
    ed[1].v = 9;
    earr = ed;
    $display("4 %p", earr);
    earr[0].q.push_back(6);
    $display("4 %0d %0d %0d", earr[0].q.size(), ed[0].q.size(), earr[1].v);
    one.v = 1;
    eq.push_back(one);
    one.v = 2;
    one.q.push_back(7);
    eq.push_back(one);
    earr = eq;
    $display("5 %p", earr);
    dq = '{1, 2, 3};
    h.pa = q;
    h.g = dq;
    h.ea = ed;
    $display("6 %0d %0d %p %p", h.pa[0].a, h.pa[1].b, h.g, h.ea);
    t();
  end
endmodule
