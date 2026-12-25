// Cells of two-dimensional member arrays of class properties through a
// handle: an invalid run-time index reads the default and drops writes, and
// a task waiting on a `ref` formal bound to a cell wakes on its change
// (SV 7.4.6, 13.5.2, 9.4.2).
typedef struct { int v; } p_t;
typedef struct { int q[$]; int v; } e_t;
typedef struct { p_t big[4][5]; int n; } c_t;
typedef struct { e_t big[4][5]; int n; } f_t;
typedef struct { p_t big[4][5]; string s; } h_t;
class c;
  c_t cc; f_t f; h_t hh;
endclass
module tb;
  c h;
  int i, j;
  task automatic watch(ref int x, input string tag);
    @(x) $display("%0d %s %0d", $time, tag, x);
  endtask
  initial begin
    h = new; i = 2; j = 3;
    h.f.big[i + 5][j].v = 1;
    h.f.big[i + 5][j].q.push_back(2);
    h.hh.big[i][j + 4].v = 3;
    $display("o %0d %0d %0d %0d", h.f.big[i + 5][j].v, h.f.big[i + 5][j].q.size(),
             h.f.big[3][4].v, h.hh.big[i][j + 4].v);
    fork
      watch(h.cc.big[2][3].v, "cc");
      watch(h.f.big[2][3].v, "f");
      watch(h.hh.big[2][3].v, "hh");
    join_none
    #1 h.cc.big[2][3].v = 30;
    #1 h.f.big[2][3].v = 31;
    #1 h.hh.big[i][j].v = 32;
    #1 $display("done");
  end
endmodule
