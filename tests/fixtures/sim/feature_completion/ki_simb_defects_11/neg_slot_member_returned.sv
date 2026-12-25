// A queue member below a cell of a 20-cell member array of a subroutine
// record returned whole rejects at the member.
typedef struct { int q[$]; int v; } e_t;
typedef struct { e_t big[20]; int n; } m_t;
typedef int iq_t[$];
module tb;
  function automatic iq_t get(input m_t r);
    return r.big[3].q;
  endfunction
  m_t x;
  initial $display("%p", get(x));
endmodule
