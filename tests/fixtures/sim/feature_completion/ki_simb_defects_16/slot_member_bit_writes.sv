// Bit-select and part-select writes into packed members of cells of member
// arrays that a subroutine record or a class record property holds in one
// slot (16 or more cells): constant and run-time bit, part and indexed
// part-selects, members of packed structures and packed arrays, two-level
// member arrays, compound updates and increments, and a bit-select out of
// range, which writes nothing. A 2-cell member array and a plain packed
// array member are the boundary.
module tb;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } p_t;
  typedef struct { int q[$]; logic [3:0] v; p_t p; logic [1:0][3:0] pa; string s; } e_t;
  typedef struct { e_t big[20]; e_t big2[4][5]; e_t sm[2]; logic [1:0][3:0] pa; int n; } m_t;
  class C;
    m_t m;
  endclass
  m_t ms;
  task t_static();
    m_t s; C h;
    int k;
    h = new;
    k = 2;
    s.big[3].v = 4'b0000;
    s.big[3].v[0] = 1'bx;
    s.big[3].v[k] = 1'b1;
    s.big[3].v[3:2] = 2'bz1;
    s.big[5].v[k +: 2] = 2'b11;
    s.sm[1].v = 4'b0;
    s.sm[1].v[1] = 1'b1;
    h.m.big[4].v = 4'b0;
    h.m.big[4].v[2] = 1'b1;
    ms.big[6].v = 4'b0;
    ms.big[6].v[1] = 1'b1;
    s.big[k].v = 4'b0;
    s.big[k].v[3] = 1'b1;
    $display("a1 %b %b %b %b %b %b", s.big[3].v, s.big[5].v, s.sm[1].v, h.m.big[4].v, ms.big[6].v,
             s.big[2].v);
    k = 1;
    s.big[3].p = 8'h00; s.big[3].pa = 8'h00; s.big2[1][2].v = 4'b0;
    s.big[3].p.lo[1] = 1'b1;
    s.big[3].p.hi[k +: 2] = 2'b11;
    s.big[3].pa[1][0] = 1'b1;
    s.big[3].pa[k][3] = 1'b1;
    s.big2[1][2].v[3] = 1'b1;
    s.big2[k][k + 1].v[0] = 1'bz;
    $display("a3 %h %h %b", s.big[3].p, s.big[3].pa, s.big2[1][2].v);
    s.big[4].v = 4'd0;
    s.big[4].v[0] = 1'b1;
    s.big[4].v[2:1] += 2'd3;
    s.big[4].v[3:2]++;
    $display("a4 %b", s.big[4].v);
    s.big[4].v[k * 8] = 1'b0;
    s.big[4].v[k + 1 +: 4] = 4'b0000;
    $display("a5 %b", s.big[4].v);
    h.m.big[19].p = 8'hff;
    h.m.big[19].p.lo[k] = 1'b0;
    h.m.big[k].v = 4'b0;
    h.m.big[k].v[k] = 1'b1;
    $display("a6 %h %b", h.m.big[19].p, h.m.big[1].v);
    s.pa = 0; s.sm[1].pa = 0;
    s.pa[1][0] = 1'b1;
    s.sm[1].pa[1][0] = 1'b1;
    s.pa[k][3] = 1'b1;
    s.sm[k].pa[0][k] = 1'b1;
    $display("a7 %h %h", s.pa, s.sm[1].pa);
  endtask
  task automatic t_auto();
    m_t s;
    s.big[3].v = 4'b0000;
    s.big[3].v[0] = 1'bx;
    s.big[3].v[2:1] = 2'b10;
    $display("a2 %b", s.big[3].v);
  endtask
  initial begin
    t_static();
    t_auto();
    $finish;
  end
endmodule
