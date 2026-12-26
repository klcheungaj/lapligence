// `%p` of whole subroutine records and class record properties whose member
// arrays of 16 or more cells, held in one slot of the record, have queue or
// dynamic-array members, and of such member arrays alone, also of two
// levels, through `$display`, `$write` and `$sformatf`, in a static and an
// automatic task. A 2-cell member array, a record without such a member
// array and a module record are the boundary.
module tb;
  typedef struct { int q[$]; int v; } e_t;
  typedef struct { int d[]; string s; } f_t;
  typedef struct { e_t big[16]; f_t fb[16]; e_t sm[2]; int q[$]; int n; } m_t;
  typedef struct { e_t g2[2][8]; int n; } w_t;
  typedef struct { e_t sm[2]; int q[$]; } s_t;
  class C;
    m_t m;
  endclass
  m_t ms;
  task t_static();
    m_t s; C h; w_t w; s_t t;
    string txt;
    h = new;
    s.big[3].q = '{1, 2}; s.big[3].v = 5; s.big[15].v = -1;
    s.fb[0].d = new[2]; s.fb[0].d[1] = 8; s.fb[1].s = "x";
    s.sm[1].q = '{4}; s.q = '{7, 8}; s.n = 9;
    h.m = s;
    h.m.big[0].q.push_back(6);
    w.g2[1][7].q = '{3}; w.n = 2;
    t.sm[0].q = '{5}; t.q = '{6};
    $display("e1 %p", s);
    $display("e2 %p", s.big);
    $display("e3 %p %p", s.sm, s.fb);
    $display("e4 %p", h.m);
    $display("e5 %p", h.m.big);
    $write("e6 %p", w);
    $write(" %p\n", w.g2);
    txt = $sformatf("%p|%p", s.big, t);
    $display("e7 %s", txt);
    ms = s;
    $display("e8 %p", ms.big);
  endtask
  task automatic t_auto(int k);
    m_t s;
    s.big[k].q = '{k, k + 1};
    s.fb[k].s = "a";
    $display("e9 %p", s);
    $display("e10 %p", s.fb);
  endtask
  initial begin
    t_static();
    t_auto(2);
    $finish;
  end
endmodule
