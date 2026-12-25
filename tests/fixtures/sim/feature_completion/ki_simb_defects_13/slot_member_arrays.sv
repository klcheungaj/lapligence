// Whole member arrays of 16 or more cells that a subroutine or class record
// holds in one item, and whole cells of them, assigned while the cells hold
// queue, dynamic, associative and string members: every copy is a deep copy
// (SV 7.6, 7.2, 10.4).
`timescale 1ns/1ns
package pk;
  typedef struct { int q[$]; int d[]; int a[string]; string s; int v; } e_t;
  typedef struct { e_t big[20]; e_t sm[2]; int n; } m_t;
  m_t pr;
endpackage
import pk::*;
typedef struct { m_t m; int k; } o_t;
typedef struct { real r; int v; } f_t;
typedef struct { f_t big[20]; int n; } mf_t;
typedef struct { e_t g[4][5]; int n; } mg_t;
class c;
  m_t m;
endclass
module tb;
  m_t mr, ms;
  e_t arr[20];
  e_t dyn[];
  e_t ev;
  f_t fv;
  int i, j, x;

  task static fill(output m_t s);
    s.big[19].v = 2;
    s.big[4].q = '{21, 22};
    s.big[15].d = new[2];
    s.big[15].d[1] = 6;
    s.big[15].a["k"] = 61;
    s.big[15].s = "fifteen";
    s.big[15].v = 15;
    s.n = 9;
  endtask

  task static t1();
    m_t r, s;
    fill(s);
    r.big = s.big;
    s.big[4].q.push_back(23);
    s.big[15].a["k"] = 0;
    $display("t1a %0d %p %p %p %s %0d", r.big[19].v, r.big[4].q, r.big[15].d, r.big[15].a,
             r.big[15].s, r.n);
    $display("t1b %p %p", s.big[4].q, s.big[15].a);
    r.big = r.big;
    $display("t1c %p %0d", r.big[4].q, r.big[15].v);
  endtask

  task static t2();
    m_t r, s;
    fill(s);
    r.big[3] = s.big[15];
    r.big[3].q.push_back(1);
    $display("t2a %p %p %p %s %0d %p", r.big[3].q, r.big[3].d, r.big[3].a, r.big[3].s,
             r.big[3].v, s.big[15].q);
    i = 15;
    j = 7;
    r.big[j] = s.big[i];
    $display("t2b %s %p %0d", r.big[7].s, r.big[7].d, r.big[7].v);
    ev = s.big[15];
    ev.s = "ev";
    $display("t2c %s %p %s", ev.s, ev.a, s.big[15].s);
    ev.q = '{5, 6};
    r.big[0] = ev;
    $display("t2d %p %s", r.big[0].q, r.big[0].s);
    r.big[16] = r.big[0];
    r.big[0].q.delete();
    $display("t2e %p %p", r.big[16].q, r.big[0].q);
    r.sm[1] = s.big[4];
    s.big[4] = r.sm[0];
    $display("t2f %p %p", r.sm[1].q, s.big[4].q);
  endtask

  task static t3();
    m_t r, s;
    fill(s);
    mr.big = s.big;
    $display("t3a %p %s", mr.big[4].q, mr.big[15].s);
    ms.big[2].q = '{7};
    r.big = ms.big;
    $display("t3b %p %p", r.big[2].q, r.big[4].q);
    arr = s.big;
    $display("t3c %p %p", arr[15].a, arr[4].q);
    arr[1].q = '{8};
    r.big = arr;
    $display("t3d %p %p", r.big[1].q, r.big[15].a);
    dyn = s.big;
    $display("t3e %0d %p %s", dyn.size(), dyn[4].q, dyn[15].s);
    mr.big[5] = s.big[15];
    $display("t3f %s %p", mr.big[5].s, mr.big[5].d);
    r.big[6] = ms.big[2];
    $display("t3g %p", r.big[6].q);
  endtask

  task static t4();
    m_t r, s;
    o_t o;
    c h, g;
    fill(s);
    o.m.big = s.big;
    $display("t4a %p", o.m.big[4].q);
    h = new;
    g = new;
    h.m.big[3].q = '{9};
    g.m.big = h.m.big;
    h.m.big[3].q.push_back(10);
    $display("t4b %p %p", g.m.big[3].q, h.m.big[3].q);
    h.m.big[9] = s.big[15];
    $display("t4c %s", h.m.big[9].s);
    pk::pr = s;
    $display("t4d %s %p %0d", pk::pr.big[15].s, pk::pr.big[4].q, pk::pr.n);
    r = pk::pr;
    $display("t4e %p %p", r.big[4].q, r.big[15].a);
    mr = s;
    $display("t4f %p %0d", mr.big[15].a, mr.n);
    ms.big[11].s = "ms";
    r = ms;
    $display("t4g %s %p", r.big[11].s, r.big[4].q);
  endtask

  task automatic ta(output int y);
    m_t r, s;
    s.big[17].q.push_back(5);
    s.big[17].v = 5;
    r.big = s.big;
    r.big[16] = s.big[17];
    y = r.big[16].q[0] + r.big[17].v;
  endtask

  function automatic int fa();
    m_t r, s;
    s.big[17].v = 1;
    s.big[17].q.push_back(6);
    r.big[2] = s.big[17];
    return r.big[2].q[0];
  endfunction

  task static t5();
    ta(x);
    $display("t5 %0d %0d", x, fa());
  endtask

  task static t6();
    mf_t a, b;
    b.big[17].v = 3;
    b.big[17].r = 1.5;
    a.big = b.big;
    $display("t6a %0d %0.1f", a.big[17].v, a.big[17].r);
    i = 17;
    j = 2;
    a.big[j] = b.big[i];
    fv = b.big[17];
    $display("t6b %0d %0.1f", a.big[2].v, fv.r);
    a.big <= b.big;
    a.big[17].v = 30;
    b.big[3].v = 4;
    a.big[j] <= b.big[3];
    a.big[2].v = 20;
    #1 $display("t6c %0d %0d", a.big[17].v, a.big[2].v);
  endtask

  task static t7();
    mg_t r, s;
    s.g[2][3].q.push_back(23);
    s.g[2][3].a["k"] = 9;
    s.g[2][3].s = "g";
    r.g = s.g;
    $display("t7a %p %p %s", r.g[2][3].q, r.g[2][3].a, r.g[2][3].s);
    r.g[1][1] = s.g[2][3];
    r.g[3] = s.g[2];
    $display("t7b %p %s %p", r.g[1][1].q, r.g[1][1].s, r.g[3][3].q);
  endtask

  initial begin
    t1();
    t2();
    t3();
    t4();
    t5();
    t6();
    t7();
    $finish;
  end
endmodule
