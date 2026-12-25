// A queue member below a cell of a 20-cell member array of a class record
// property as the target of a timing-controlled assignment rejects at the
// member: the alias a statement binds serves only its own extent.
`timescale 1ns/1ns
typedef struct { int q[$]; int v; } e_t;
typedef struct { e_t big[20]; int n; } m_t;
class holder_c;
  m_t m;
endclass
module tb;
  holder_c h;
  initial begin
    h = new;
    h.m.big[19].q.push_back(7);
    h.m.big[19].q[0] = #1 5;
    $display("%p", h.m.big[19].q);
  end
endmodule
