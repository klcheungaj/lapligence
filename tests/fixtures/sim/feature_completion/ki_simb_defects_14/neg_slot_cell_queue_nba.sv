// A whole queue member below a cell of a member array of 20 cells, which
// the element holds in one item, written nonblocking: still rejected at its
// location (the 2-cell form is `member_cell_nbas`).
`timescale 1ns/1ns
module tb;
  typedef struct { int q[$]; int v; } e_t;
  typedef struct { e_t sm[2]; e_t big[20]; int n; } m_t;
  m_t arr[2];
  initial begin
    arr[1].big[4].q <= '{3};
    #1 $display("%p", arr[1].big[4].q);
  end
endmodule
