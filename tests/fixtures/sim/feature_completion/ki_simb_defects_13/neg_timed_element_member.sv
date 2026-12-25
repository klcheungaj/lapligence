// A queue member of a record element of an array, which only a statement
// without timing control binds, as the target of a blocking assignment with
// an intra-assignment delay rejects at its location: a member of the element
// and (`-D CELL`) one below a cell of a member array of 20 cells. `-D NBA`
// writes a queue member below a member-array cell nonblocking with a delay.
`timescale 1ns/1ns
module tb;
  typedef struct { int q[$]; int v; } e_t;
  typedef struct { e_t sm[2]; e_t big[20]; int q2[$]; int n; } m_t;
  m_t arr[2];
  initial begin
`ifdef NBA
    arr[1].sm[1].q <= #1 '{1};
`elsif CELL
    arr[1].big[4].q = #1 '{1};
`else
    arr[1].q2 = #1 '{1};
`endif
    #2 $display("%p %p", arr[1].q2, arr[1].sm[1].q);
  end
endmodule
