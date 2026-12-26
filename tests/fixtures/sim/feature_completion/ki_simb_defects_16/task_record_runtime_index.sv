// Cells of member arrays of subroutine records and class record properties
// selected by a run-time index: `%p` of a whole cell, also through
// `$sformatf`, members read and written, whole cells copied in both
// directions, also to and from records of integral members held as one
// packed value, and compared with `===` and `!==` (an index that selects no
// cell is decision S07-D1). Member arrays of 20 cells are held in one slot of
// the record; 2-cell arrays and a module record's 4-cell array are the
// boundary.
module tb;
  typedef struct { int q[$]; int v; string s; } e_t;
  typedef struct { int a; int b; } p_t;
  typedef struct { int a; logic [3:0] v; } x_t;
  typedef struct { e_t big[20]; e_t sm[2]; p_t pb[20]; x_t xb[20]; p_t ps[3]; int n; } m_t;
  typedef struct { p_t rows[4]; string s; } tab_t;
  class C;
    m_t m;
  endclass
  tab_t r;
  p_t mp;
  task t_static();
    m_t s; C h; e_t e; p_t p; x_t x;
    int k;
    string txt;
    h = new;
    s.big[4].v = 5; s.big[4].q = '{1, 2}; s.big[4].s = "ab";
    s.sm[1].v = 6; s.sm[1].q = '{3}; s.sm[1].s = "cd";
    s.pb[4] = '{7, 8}; s.ps[1] = '{9, 10};
    k = 8;
    $display("b1 %p", s.big[k - 4]);
    k = 1;
    $display("b2 %p %p", s.sm[k], s.ps[k]);
    $display("b3 %0d %0d %s", s.big[k + 3].v, s.big[k + 3].q.size(), s.big[k + 3].s);
    s.big[k + 9].v = 9;
    s.big[k + 9].q.push_back(11);
    s.big[k + 9].s = "zz";
    $display("b4 %p", s.big[10]);
    s.big[k] = s.big[4];
    e = s.big[k + 9];
    $display("b5 %p %p", s.big[1], e);
    k = 4;
    txt = $sformatf("%p|%p", s.big[k], s.pb[k]);
    $display("b9 %s", txt);
    p = s.pb[k];
    $display("b10 %0d %0d", p.a, p.b);
    p.b = 20;
    s.pb[k + 1] = p;
    $display("b11 %p %p", s.pb[5], s.pb[k + 1]);
    $display("b12 %b %b %b %b", s.pb[k + 1] === p, p === s.pb[k], s.pb[k] !== p, s.pb[5] === p);
    x = '{3, 4'b10x1};
    s.xb[k] = x;
    $display("b13 %b %b %b", s.xb[k] === x, x !== s.xb[k], s.xb[k + 1] === x);
    $display("b14 %b", s.xb[k] == x);
    h.m.big[k + 15].s = "hz"; h.m.big[19].q = '{5, 6, 7};
    k = 19;
    $display("b15 %p", h.m.big[k]);
    h.m.pb[k] = p;
    $display("b16 %p %b", h.m.pb[19], h.m.pb[k] === s.pb[5]);
  endtask
  task automatic t_auto(int k);
    m_t s;
    s.big[k].s = "au";
    s.big[k].q = '{k};
    $display("b17 %p", s.big[k]);
    s.pb[k].a = k;
    $display("b18 %p", s.pb[k]);
  endtask
  initial begin
    int i;
    t_static();
    t_auto(3);
    mp = '{9, 8};
    i = 2;
    r.rows[i] = mp;
    $display("b19 %0d %0d %p", r.rows[2].a, r.rows[2].b, r.rows[i]);
    mp = r.rows[i - 1];
    $display("b20 %p %b", mp, r.rows[i] === mp);
    $finish;
  end
endmodule
