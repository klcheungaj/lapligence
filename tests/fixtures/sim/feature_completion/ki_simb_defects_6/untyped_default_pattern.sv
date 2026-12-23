// IEEE 1800-2009 10.8: a default correspondence is not an assignment-like
// context, so its value cannot be an untyped assignment pattern (10.9).
`timescale 1ns/1ns
module tb;
  typedef logic [3:0] quad_t[4];
  quad_t a[3];
  initial begin
    a = '{default: '{4'h7, 4'h1, 4'h2, 4'h3}};
    $display("%h", a[0][0]);
    $finish;
  end
endmodule
