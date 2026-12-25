// Two- and three-dimensional record member arrays of class properties
// reached through a handle, a handle chain and `this`: packed properties,
// native ones with a string member and with queue members below cells of
// fewer and of 16 or more cells (SV 7.4.5, 8.5).
typedef struct { int v; } p_t;
typedef struct { int q[$]; int v; } e_t;
typedef struct { p_t big[2][2]; int n; } b_t;
typedef struct { p_t big[4][5]; int n; } c_t;
typedef struct { e_t big[2][2]; int n; } d_t;
typedef struct { e_t big[4][5]; int n; } f_t;
typedef struct { p_t big[4][5]; string s; } h_t;
typedef struct { p_t big[2][3][4]; int n; } k_t;
class c;
  b_t b; c_t cc; d_t d; f_t f; h_t hh; k_t k;
  c nxt;
  function void m(int i, int j);
    cc.big[i][j].v = 70; f.big[i][j].v = 71; hh.big[i][j].v = 72;
    d.big[0][0].q.push_back(73);
    $display("m %0d %0d %0d %p", cc.big[i][j].v, f.big[i][j].v, hh.big[i][j].v, d.big[0][0]);
  endfunction
endclass
module tb;
  c h;
  int i, j;
  initial begin
    h = new; h.nxt = new; i = 2; j = 3;
    h.b.big[1][1].v = 1; h.b.big[0][1].v = 2;
    $display("b %0d %0d %p", h.b.big[1][1].v, h.b.big[i - 2][j - 2].v, h.b);
    h.cc.big[3][4].v = 3; h.cc.big[i][j].v = 4; h.cc.big[i][j].v += 1;
    $display("cc %0d %0d %0d", h.cc.big[3][4].v, h.cc.big[2][3].v, h.cc.big[i + 1][j + 1].v);
    h.cc.big[1][2] = '{v: 6};
    $display("cc %p %p", h.cc.big[1][2], h.cc.big[1]);
    h.cc.big[i + 5][j].v = 7;
    $display("cc %0d %0d", h.cc.big[i + 5][j].v, h.cc.big[1][2].v);
    h.d.big[1][0].v = 8; h.d.big[1][0].q = '{8, 9}; h.d.big[1][1].q.push_back(10);
    $display("d %p %p %0d %0d", h.d.big[1][0], h.d.big[1][1].q, h.d.big[1][1].q[0], h.d.big[i - 1][j - 3].v);
    h.f.big[3][4].v = 11; h.f.big[i][j].v = 12; h.f.big[i][j].q.push_back(13);
    h.f.big[3][4].q.push_back(14); h.f.big[3][4].q[0] = 15;
    $display("f %0d %0d %p %p %0d", h.f.big[3][4].v, h.f.big[2][3].v, h.f.big[2][3].q, h.f.big[i + 1][j + 1].q, h.f.big[i][j].q.size());
    h.hh.s = "x"; h.hh.big[0][0].v = 16; h.hh.big[i][j].v = 17;
    h.hh.big[3] = '{'{v: 18}, '{v: 18}, '{v: 18}, '{v: 18}, '{v: 19}};
    $display("hh %s %0d %0d %p", h.hh.s, h.hh.big[0][0].v, h.hh.big[2][3].v, h.hh.big[3]);
    h.k.big[1][2][3].v = 20; h.k.big[i - 1][j - 1][j].v += 1;
    $display("k %0d %0d", h.k.big[1][2][3].v, h.k.big[i - 1][i][j].v);
    h.nxt.cc.big[3][4].v = 22; h.nxt.f.big[3][4].v = 23;
    $display("nxt %0d %0d %0d", h.nxt.cc.big[3][4].v, h.nxt.f.big[i + 1][j + 1].v, h.cc.big[3][4].v);
    h.m(1, 2);
    $display("m %0d %0d %0d %p", h.cc.big[1][2].v, h.f.big[1][2].v, h.hh.big[1][2].v, h.d.big[0][0].q);
  end
endmodule
