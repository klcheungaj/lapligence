// Whole member arrays of 16 or more cells of records with integral members,
// held in one slot of a subroutine record or class record property,
// compared with `==`, `!=`, `===` and `!==` in conditions, assignments and
// displays: with each other, with a module record's member array, with a
// class record property's and with a fixed-array variable on either side.
// Four-state cells: an X or Z bit gives an unknown `==` unless another cell
// differs in a known bit.
module tb;
  typedef struct { logic [7:0] v; bit [3:0] u; } e_t;
  typedef struct { e_t big[20]; e_t sm[3]; int n; } m_t;
  class C;
    m_t m;
  endclass
  m_t ms;
  e_t arr20[20];
  task automatic fill(ref m_t x);
    foreach (x.big[k]) begin
      x.big[k].v = k;
      x.big[k].u = k[3:0];
    end
  endtask
  task automatic t(int phase);
    m_t s, r;
    C h, g;
    int same;
    bit hit;
    fill(s);
    r = s;
    h = new;
    g = new;
    h.m = s;
    g.m = s;
    if (phase == 1) begin
      r.big[7].u = 4'hf;
      g.m.big[19].v = 8'bz;
    end
    if (phase == 2) begin
      r.big[2].v = 8'bx;
      arr20[0].u = 4'h9;
    end
    same = (s.big == r.big);
    hit = s.big !== r.big;
    $display("p%0d a %0d %0d %0d %0d %b", phase, same, hit, s.big === r.big, s.big != r.big,
             s.big == r.big);
    if (h.m.big == g.m.big) $display("p%0d b eq", phase);
    else $display("p%0d b ne", phase);
    $display("p%0d c %0d %0d %b", phase, h.m.big === g.m.big, h.m.big != s.big, g.m.big == s.big);
    $display("p%0d d %0d %0d %0d %0d", phase, s.big == ms.big, ms.big == r.big, s.big == arr20,
             arr20 === r.big);
    $display("p%0d e %0d %0d", phase, h.m.big == arr20, arr20 != g.m.big);
  endtask
  initial begin
    foreach (arr20[k]) begin
      arr20[k].v = k;
      arr20[k].u = k[3:0];
    end
    fill(ms);
    t(0);
    t(1);
    t(2);
  end
endmodule
