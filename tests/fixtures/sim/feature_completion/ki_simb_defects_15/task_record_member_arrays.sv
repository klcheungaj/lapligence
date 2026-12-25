// Elements and whole member arrays of 16 or more cells, which subroutine
// records and class record properties hold in one slot, whose element type
// has queue, dynamic or associative members: `%p` of an element, an element
// compared with `==`, `!=`, `===` and `!==` (SV 11.4.5), and whole member
// arrays compared with each other, with a module record's member array and
// with fixed-array variables of a module, a task and a class (SV 7.6),
// in a static and an automatic task. A 15-cell member array is the boundary.
`timescale 1ns/1ns
module tb;
  typedef struct { int q[$]; int v; } e_t;
  typedef struct { int q[$]; logic [3:0] v; string s; } x_t;
  typedef struct { int d[]; int a[int]; } f_t;
  typedef struct { e_t sm[15]; e_t big[20]; x_t xb[16]; e_t big2[4][5]; f_t fb[16]; int n; } m_t;
  class C;
    m_t m;
    e_t ca[20];
  endclass
  m_t ms;
  e_t arr20[20];
  task t_static();
    m_t r, s;
    C h, g;
    e_t la[20];
    int k;
    string txt;
    h = new;
    g = new;
    k = 4;
    s.big[4].v = 3; s.big[4].q = '{1, 2};
    r.big[4].v = 3; r.big[4].q = '{1, 2};
    h.m.big[4].v = 5; h.m.big[4].q = '{7};
    g.m.big[4].v = 5; g.m.big[4].q = '{7};
    ms.big[4].v = 3; ms.big[4].q = '{1, 2};
    $display("s1 %p | %p", s.big[4], h.m.big[4]);
    $display("s2 %0d %0d %0d %0d %0d", s.big[4] == r.big[4], s.big == r.big, h.m.big == g.m.big,
             s.big == ms.big, h.m.big[4] != g.m.big[4]);
    r.big[4].q[1] = 9; g.m.big[4].v = 6; ms.big[4].q.push_back(0);
    $display("s3 %p | %p", r.big[4], g.m.big[4]);
    $display("s4 %0d %0d %0d %0d %0d", s.big[4] == r.big[4], s.big == r.big, h.m.big == g.m.big,
             s.big == ms.big, h.m.big[4] != g.m.big[4]);
    $display("s5 %0d %0d %0d", s.big[k] == r.big[k], s.big[k] != r.big[5], s.big[k + 1] == r.big[5]);
    txt = $sformatf("%p", s.big[4]);
    $display("s6 %s", txt);
    $write("s7 %p\n", s.big[0]);
    if (s.big[4] != r.big[4]) $display("s8 differ");
    s.sm[14].q = '{4}; r.sm[14].q = '{4};
    $display("s9 %p %0d %0d", s.sm[14], s.sm[14] == r.sm[14], s.sm == r.sm);
    s.xb[2].v = 4'b10x1; s.xb[2].q = '{1}; s.xb[2].s = "ab";
    r.xb[2].v = 4'b10x1; r.xb[2].q = '{1}; r.xb[2].s = "ab";
    $display("x1 %0d %0d %0d %0d", s.xb[2] == r.xb[2], s.xb[2] === r.xb[2], s.xb[2] != r.xb[2],
             s.xb[2] !== r.xb[2]);
    $display("x2 %0d %0d", s.xb == r.xb, s.xb === r.xb);
    r.xb[2].s = "ac";
    $display("x3 %0d %0d %0d", s.xb[2] == r.xb[2], s.xb[2] === r.xb[2], s.xb === r.xb);
    s.big2[1][2].q = '{5}; r.big2[1][2].q = '{5};
    $display("x4 %0d %0d %p", s.big2[1] == r.big2[1], s.big2 === r.big2, s.big2[1][2]);
    r.big2[3][4].v = 1;
    $display("x5 %0d %0d", s.big2[1] === r.big2[1], s.big2 === r.big2);
    s.fb[3].d = new[2]; s.fb[3].a[7] = 1; r.fb[3].d = new[2]; r.fb[3].a[7] = 1;
    $display("x6 %0d %0d", s.fb[3] == r.fb[3], s.fb == r.fb);
    r.fb[3].a[8] = 0;
    $display("x7 %0d %0d", s.fb[3] == r.fb[3], s.fb == r.fb);
    arr20 = s.big; la = s.big; h.ca = s.big;
    $display("y1 %0d %0d %0d %0d", s.big === arr20, arr20 === s.big, s.big === la, s.big === h.ca);
    $display("y2 %0d %0d %0d", s.big[4] == arr20[4], arr20[4] == s.big[4], h.m.big == h.ca);
    arr20[4].q[0] = 7;
    $display("y3 %0d %0d %0d", s.big !== arr20, s.big[4] == arr20[4], s.big[4] != la[4]);
  endtask
  task automatic t_auto();
    m_t r, s;
    C h, g;
    h = new;
    g = new;
    s.big[4].v = 3; s.big[4].q = '{1, 2};
    r.big[4].v = 3; r.big[4].q = '{1, 2};
    h.m.big[4].v = 5; h.m.big[4].q = '{7};
    g.m.big[4].v = 5; g.m.big[4].q = '{7};
    $display("a1 %p | %p", s.big[4], h.m.big[4]);
    $display("a2 %0d %0d %0d %0d", s.big[4] == r.big[4], s.big == r.big, h.m.big == g.m.big,
             s.big == ms.big);
    r.big[19].v = 1; h.m.big[0].q.push_back(1);
    $display("a3 %0d %0d %0d %0d", s.big[4] == r.big[4], s.big == r.big, h.m.big == g.m.big,
             s.big != ms.big);
  endtask
  initial begin
    t_static();
    t_auto();
    $finish;
  end
endmodule
