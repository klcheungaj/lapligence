// `%p` of a whole descriptor array, or of a row of one, wider than a packed
// value can be (2^20 bits): printed from its cells (IEEE 1800-2009 21.2.1.7).
// Elements are signed or enums, which print the same in every simulator.
`timescale 1ns/1ns
module tb;
  typedef enum bit [1023:0] {IDLE, BUSY, DONE} state_t;
  typedef struct packed { logic signed [31:0] a; logic signed [991:0] b; } pair_t;
  logic signed [1023:0] w[3][1100];
  bit signed [1023:0] dn[1099:0];
  state_t st[2][1100];
  pair_t pr[2][1100];
  logic signed [511:0] g[2][3][700];
  int k;
  initial begin
    w[1][0] = -1; w[1][1099] = 5;
    dn[1099] = 3; dn[0] = -2;
    st[1][2] = BUSY; st[1][1099] = DONE;
    pr[0][1] = '{a: 7, b: -8};
    g[1][2][0] = 9; g[1][0][699] = -4;
    $display("w1 %p", w[1]);
    $display("dn %p", dn);
    $display("st1 %p", st[1]);
    $display("pr0 %p", pr[0]);
    $display("g1 %p", g[1]);
    k = 2;
    $display("g12 %p", g[1][k]);
    w[2][3] = 6;
    $display("w2 %p", w[k]);
    k = 7;
    $display("w7 %p", w[k]);
    #1 $finish;
  end
endmodule
