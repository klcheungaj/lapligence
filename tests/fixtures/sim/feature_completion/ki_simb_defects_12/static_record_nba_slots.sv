// A whole-record nonblocking assignment to a static subroutine record also
// commits the record's 20-cell member array, which the record holds in one
// item: blocking writes in the same time step are undone, a later NBA wins,
// waits on a cell wake at the commit (SV 10.4.2, 4.9.4, 9.4.2).
`timescale 1ns/1ns
module tb;
  typedef struct { real r; int v; chandle h; } e_t;
  typedef struct { e_t big[20]; int n; } m_t;
  typedef struct { m_t m; int k; } o_t;
  m_t mod_r, mod_s;
  int i;
  task static t1();
    m_t r, s;
    s.big[19].v = 1; s.big[19].r = 1.5; s.big[0].v = 10; s.n = 1;
    #1;
    r <= s;
    r.big[19].v = 5; r.big[19].r = 5.5; r.big[0].v = 50; r.n = 5;
    $display("t1a v=%0d r=%0.1f v0=%0d n=%0d", r.big[19].v, r.big[19].r, r.big[0].v, r.n);
    #1 $display("t1b v=%0d r=%0.1f v0=%0d n=%0d", r.big[19].v, r.big[19].r, r.big[0].v, r.n);
  endtask
  task static t2();
    o_t r, s;
    s.m.big[18].v = 3; s.k = 3;
    r <= s;
    r.m.big[18].v = 8; r.k = 8;
    #1 $display("t2 v=%0d k=%0d", r.m.big[18].v, r.k);
  endtask
  task static t3();
    m_t r, s1, s2;
    s1.big[16].v = 6; s2.big[16].v = 7;
    r <= s1;
    r <= s2;
    r.big[16].v = 12;
    #1 $display("t3 v=%0d", r.big[16].v);
  endtask
  task static t4();
    m_t r, s;
    s.big[15].v = 13;
    r <= s;
    i = 15;
    r.big[i].v = 14;
    r.big[i].r = 2.5;
    #1 $display("t4 v=%0d r=%0.1f", r.big[i].v, r.big[i].r);
  endtask
  function static int f5(int x);
    m_t r, s;
    if (x == 0) return r.big[14].v;
    s.big[14].v = x;
    r.big[14].v = 2 * x;
    r <= s;
    r.big[14].v = 3 * x;
    return r.big[14].v;
  endfunction
  task static t5();
    $display("t5a f=%0d", f5(7));
    #1 $display("t5b v=%0d", f5(0));
  endtask
  task static t6();
    mod_s.big[19].v = 21;
    mod_r <= mod_s;
    mod_r.big[19].v = 22;
    #1 $display("t6 v=%0d", mod_r.big[19].v);
  endtask
  task static t7();
    m_t r, s;
    s.big[19].v = 3;
    r <= s;
    @(r.big[19].v) $display("t7 woke at %0t v=%0d", $time, r.big[19].v);
  endtask
  task static t8();
    m_t r, s;
    s.big[12].r = 4.5;
    #1 r <= s;
    r.big[12].r = 1.0;
    @(r.big[12].r) $display("t8 woke at %0t r=%0.1f", $time, r.big[12].r);
  endtask
  task static t9();
    m_t r, s;
    r.big[11].h = null;
    #2 r <= s;
    r.big[11].v = 1;
    #1 $display("t9 null=%0d v=%0d", r.big[11].h == null, r.big[11].v);
  endtask
  initial begin
    t1(); t2(); t3(); t4(); t5(); t6();
    fork t7(); t8(); t9(); join
    $finish;
  end
endmodule
