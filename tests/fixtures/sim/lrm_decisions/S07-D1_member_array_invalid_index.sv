// Decision S07-D1: an index outside the bounds of a member array of a
// subroutine record or a class record property, or one with an X or Z bit,
// is invalid. A read of the cell or of one of its members returns the
// default of its type, a whole-cell or member write does nothing, and the run
// continues; the 20-cell member arrays are held in one slot of the record.
//
// IEEE 1800-2009 7.4.6 (SystemVerilog-1800-2009.txt L8235-8238): "If an index
// expression is out of the address bounds or if any bit in the address is X
// or Z, then the index shall be invalid. The result of reading from an array
// with an invalid index shall return the default uninitialized value for the
// array element type. Writing to an array with an invalid index shall perform
// no operation." Some simulators stop with a fatal error at such a read or
// write; llg follows the clause text.
module tb;
  typedef struct { int q[$]; int v; string s; } e_t;
  typedef struct { int a; int b; } p_t;
  typedef struct { e_t big[20]; e_t sm[2]; p_t pb[20]; int n; } m_t;
  class C;
    m_t m;
  endclass
  task t_static();
    m_t s; C h; e_t e; p_t p;
    int k;
    logic [4:0] u;
    h = new;
    s.big[4].v = 5; s.big[4].q = '{1, 2}; s.big[4].s = "ab";
    s.pb[4] = '{7, 8};
    e = s.big[4]; p = s.pb[4];
    k = 25;
    $display("r1 %p %p %p", s.big[k], s.pb[k], s.sm[k]);
    $display("r2 %0d %0d \"%s\" %0d", s.big[k].v, s.big[k].q.size(), s.big[k].s, s.pb[k].b);
    s.big[k].v = 1;
    s.big[k] = e;
    s.pb[k] = '{1, 1};
    s.pb[k].a = 3;
    h.m.big[k] = e;
    u = 5'bx0100;
    $display("r3 %p %p", s.big[u], s.pb[u]);
    s.pb[u] = '{2, 2};
    s.big[u].s = "x";
    p = s.pb[k];
    e = s.big[u];
    $display("r4 %p %p %p %p", s.pb[4], s.big[4], p, e);
    $display("r5 %0d %0d", s.pb[k] === p, h.m.big[k].q.size());
  endtask
  initial begin
    t_static();
    $finish;
  end
endmodule
