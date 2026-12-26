// Whole member arrays of strings, handles, ints, reals and four-state
// vectors in subroutine records and class record properties compared with
// `==`, `!=`, `===` and `!==`: with each other, with a module record's
// member array and with fixed-array variables of a module, a task and a
// class, on either side, in conditions and assignments. Arrays of 16 or more
// strings or handles are held in one slot of the record; 15-cell arrays and
// the integral arrays, held one leaf per cell, are the boundary. Cells pair
// left to right also when the ranges run in opposite directions.
module tb;
  class K;
    int id;
  endclass
  typedef struct {
    int ib[20]; int idn[19:0]; string sb[16]; string s15[15]; real rb[16]; logic [5:0] lb[18]; K cb[16]; int n;
  } m_t;
  class C;
    m_t m;
    int ca[20];
    string cs[16];
  endclass
  m_t ms;
  int iarr[20];
  int idesc[19:0];
  string sdesc[15:0];
  string sarr[16];
  real rarr[16];
  logic [5:0] larr[18];
  K karr[16];
  K k1;
  task automatic fill(ref m_t x);
    foreach (x.ib[k]) x.ib[k] = k * 3;
    foreach (x.idn[k]) x.idn[k] = (19 - k) * 3;
    foreach (x.sb[k]) x.sb[k] = "s";
    foreach (x.s15[k]) x.s15[k] = "t";
    foreach (x.rb[k]) x.rb[k] = k * 0.5;
    foreach (x.lb[k]) x.lb[k] = k;
    foreach (x.cb[k]) x.cb[k] = k1;
  endtask
  task automatic t(int phase);
    m_t s, r;
    C h, g;
    int la[20];
    int ld[19:0];
    string ls[16];
    bit same;
    fill(s);
    r = s;
    h = new; g = new;
    h.m = s; g.m = s;
    la = iarr; ls = sarr;
    foreach (ld[k]) ld[k] = (19 - k) * 3;
    h.ca = iarr; h.cs = sarr;
    if (phase == 1) begin
      r.sb[15] = "u"; r.s15[0] = "v"; r.ib[19] = -1; r.cb[3] = null; r.lb[2] = 6'bx;
      g.m.sb[0] = "w";
      sarr[7] = "x"; iarr[0] = 1; rarr[15] = 9.0; karr[4] = null; larr[17] = 6'bz;
    end
    $display("p%0d a %b %b %b %b", phase, s.sb == r.sb, s.sb != r.sb, s.sb === r.sb, s.sb !== r.sb);
    $display("p%0d b %b %b %b %b", phase, s.sb == sarr, sarr == s.sb, s.sb == ms.sb, ms.sb != s.sb);
    $display("p%0d c %b %b %b %b", phase, s.ib == iarr, iarr != s.ib, s.ib == la, h.ca == s.ib);
    $display("p%0d d %b %b %b", phase, s.ib == ms.ib, s.rb == rarr, rarr == r.rb);
    $display("p%0d e %b %b %b %b", phase, s.lb == r.lb, s.lb === r.lb, s.lb == larr, larr === s.lb);
    $display("p%0d f %b %b %b", phase, s.cb == r.cb, s.cb == karr, karr != s.cb);
    $display("p%0d g %b %b %b %b", phase, h.m.sb == g.m.sb, h.m.sb == s.sb, h.cs == s.sb, s.sb == ls);
    $display("p%0d h %b %b %b", phase, s.s15 == r.s15, h.m.ib == iarr, h.m.cb === g.m.cb);
    if (s.sb == r.sb) $display("p%0d i eq", phase);
    else $display("p%0d i ne", phase);
    same = s.ib == iarr;
    $display("p%0d j %b %b", phase, same, s.sb !== sarr);
    $display("p%0d k %b %b %b %b %b", phase, s.idn == iarr, s.idn == ld, s.ib == idesc, ld == s.ib,
             s.sb == sdesc);
    ld[0] = 1;
    $display("p%0d l %b %b", phase, s.ib == ld, s.idn != ld);
  endtask
  initial begin
    k1 = new;
    foreach (iarr[k]) iarr[k] = k * 3;
    foreach (idesc[k]) idesc[k] = (19 - k) * 3;
    foreach (sdesc[k]) sdesc[k] = "s";
    foreach (sarr[k]) sarr[k] = "s";
    foreach (rarr[k]) rarr[k] = k * 0.5;
    foreach (larr[k]) larr[k] = k;
    foreach (karr[k]) karr[k] = k1;
    foreach (ms.sb[k]) ms.sb[k] = "s";
    foreach (ms.ib[k]) ms.ib[k] = k * 3;
    t(0);
    t(1);
  end
endmodule
