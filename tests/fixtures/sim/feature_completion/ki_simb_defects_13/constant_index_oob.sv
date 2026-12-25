// A constant index outside a member array of a native value (a class
// property record selected through a handle, a static and an automatic
// subroutine record) reads the default of the element type and drops a
// write (SV 7.4.6), below and at 16 cells and in two dimensions; the
// frontend warns at each such select. `-D DYN` adds records with queue and
// string members.
module tb;
  typedef struct { real r; int v; } f_t;
  typedef struct { f_t big[20]; f_t sm[3]; int w[20]; } h_t;
  typedef struct { f_t big[4][5]; int n; } d_t;
`ifdef DYN
  typedef struct { int q[$]; int v; string s; } e_t;
  typedef struct { e_t big[20]; e_t sm[3]; int n; } g_t;
`endif
  class c;
    h_t k;
    d_t d;
`ifdef DYN
    g_t g;
`endif
  endclass
  c h;
  int x;

  task static ts();
    h_t u;
    u.big[2].v = 4;
    u.big[22].v = 2;
    $display("static %0d %0d %0d", u.big[22].v, u.big[2].v, u.sm[3].v);
  endtask

  task automatic ta();
    h_t u;
    u.sm[1].r = 0.5;
    u.sm[-1].r = 2.5;
    u.big[20].v = 7;
    $display("automatic %0.1f %0.1f %0d %0d", u.sm[1].r, u.sm[-1].r, u.big[20].v, u.w[30]);
  endtask

`ifdef DYN
  task automatic td();
    g_t s;
    s.big[21].v = 5;
    s.big[21].q.push_back(3);
    s.sm[3].s = "y";
    s.sm[2].s = "z";
    $display("dyn sub %0d %0d '%s' '%s'", s.big[21].v, s.big[21].q.size(), s.sm[3].s, s.sm[2].s);
  endtask
`endif

  initial begin
    h = new;
    h.k.big[19].v = 9;
    h.k.big[25].v = 3;
    h.k.big[25].r = 1.5;
    h.k.sm[4].v = 6;
    $display("handle %0d %0.1f %0d %0d %0d", h.k.big[25].v, h.k.big[25].r, h.k.sm[4].v,
             h.k.big[19].v, h.k.w[25]);
    h.d.big[7][3].v = 3;
    h.d.big[1][9].v = 5;
    h.d.big[1][4].v = 1;
    $display("rows %0d %0d %0d", h.d.big[7][3].v, h.d.big[1][9].v, h.d.big[1][4].v);
    x = h.k.big[25].v + 1;
    $display("expr %0d", x);
    ts();
    ta();
`ifdef DYN
    h.g.big[25].v = 3;
    h.g.big[25].s = "x";
    h.g.big[25].q.push_back(1);
    h.g.sm[5].v = 8;
    h.g.big[1].q.push_back(2);
    $display("dyn %0d '%s' %0d %p %0d %0d", h.g.big[25].v, h.g.big[25].s, h.g.big[25].q.size(),
             h.g.big[25].q, h.g.sm[5].v, h.g.big[1].q[0]);
    td();
`endif
  end
endmodule
