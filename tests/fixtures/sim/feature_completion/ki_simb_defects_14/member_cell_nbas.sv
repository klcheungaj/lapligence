// Nonblocking writes below a member-array cell of a record element of a
// module array whose record type has queue members (SV 10.4.2): a whole
// queue member, an integral, string and real member of a cell of an array
// below 16 cells, an integral member of a cell of a 20-cell array and of a
// two-dimensional member array, an intra-assignment delay, two writes to one
// member in a time step and a write whose element a blocking assignment
// replaces before the NBA region. The value is taken at issue and stored in
// the NBA region; a waiter on a member wakes there.
`timescale 1ns/1ns
module tb;
  typedef struct { int q[$]; int v; string s; real r; } e_t;
  typedef struct { e_t sm[2]; e_t big[20]; e_t sm2[2][2]; int n; } m_t;
  m_t arr[2];
  m_t tmp;
  int x = 2;
  event go;
  initial begin
    @(arr[1].sm[1].v);
    $display("%0t wake %0d %p", $time, arr[1].sm[1].v, arr[1].sm[1].q);
  end
  initial begin
    @go;
    x = 3;
    tmp.n = 4;
    tmp.sm[0].q = '{8};
    arr[0] = tmp;
    $display("%0t replaced %p %0d %0d x=%0d", $time, arr[0].sm[0].q, arr[0].sm[1].v, arr[0].n, x);
  end
  initial begin
    #1;
    arr[1].sm[1].q <= '{1, x};
    arr[1].sm[1].v <= 5;
    arr[1].sm[0].s <= "ab";
    arr[1].sm[0].r <= 1.5;
    arr[1].big[4].v <= 6;
    arr[1].big[4].v <= 7;
    arr[1].sm2[1][0].v <= 3;
    arr[1].sm[0].v <= #2 9;
    arr[0].sm[0].q <= '{7};
    arr[0].sm[1].v <= 11;
    -> go;
    $display("%0t issue %p %0d '%s' %0.1f %0d %0d %0d", $time, arr[1].sm[1].q, arr[1].sm[1].v,
             arr[1].sm[0].s, arr[1].sm[0].r, arr[1].big[4].v, arr[1].sm2[1][0].v, arr[1].sm[0].v);
    #0 $display("%0t inactive %p %0d", $time, arr[1].sm[1].q, arr[1].sm[1].v);
    #1 $display("%0t done %p %0d '%s' %0.1f %0d %0d %0d", $time, arr[1].sm[1].q, arr[1].sm[1].v,
                arr[1].sm[0].s, arr[1].sm[0].r, arr[1].big[4].v, arr[1].sm2[1][0].v,
                arr[1].sm[0].v);
    $display("%0t element %p %0d %0d", $time, arr[0].sm[0].q, arr[0].sm[1].v, arr[0].n);
    #2 $display("%0t timed %0d", $time, arr[1].sm[0].v);
    $finish;
  end
endmodule
