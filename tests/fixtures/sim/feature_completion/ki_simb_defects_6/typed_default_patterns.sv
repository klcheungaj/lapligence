// Typed values of default keys: an assignment pattern expression has a
// self-determined type (IEEE 1800-2009 10.9), so it may be a default value.
`timescale 1ns/1ns
module tb;
  typedef logic [3:0] quad_t[4];
  typedef int row_t[3];
  typedef struct { int a; logic [7:0] b[2]; } rec_t;
  typedef logic [64:0] wide_t;
  quad_t a[3];
  int n[2][3];
  rec_t r[2];
  wide_t w[2][2];
  initial begin
    a = '{default: quad_t'{4'h7, 4'h1, 4'h2, 4'h3}};
    foreach (a[i, j]) $display("a[%0d][%0d]=%h", i, j, a[i][j]);
    n = '{1: '{7, 8, 9}, default: row_t'{default: 5}};
    foreach (n[i, j]) $display("n[%0d][%0d]=%0d", i, j, n[i][j]);
    r = '{default: rec_t'{a: -3, b: '{8'hab, 8'hcd}}};
    foreach (r[i]) $display("r[%0d]=%0d %h %h", i, r[i].a, r[i].b[0], r[i].b[1]);
    w = '{default: 65'h1_2345_6789_abcd_ef01};
    foreach (w[i, j]) $display("w[%0d][%0d]=%h", i, j, w[i][j]);
    $finish;
  end
endmodule
