// A queue member of a member-array cell selected at run time in a condition,
// which a statement may evaluate again or after it starts, rejects at the
// member; `-D WAIT` names it in a `wait`.
module tb;
  typedef struct { int q[$]; int v; } e_t;
  typedef struct { e_t e[4]; int n; } m_t;
  m_t mr;
  int i;
  initial begin
    i = 1;
`ifdef WAIT
    wait (mr.e[i].q.size() == 0);
`else
    if (mr.e[i].q.size() == 0) $display("empty");
`endif
  end
endmodule
