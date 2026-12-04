// A model with the VPI catalog keeps its procedures threads (37.40) beside
// combinational members (vpi_member_threads.c): `always_comb`, `always @*`
// and the initial procedure start threads; the continuous assignment, a
// member, starts none.
`timescale 1ns/1ns
module tb;
  logic a;
  logic b, c, d;
  assign b = ~a;
  always_comb c = ~b;
  always @* d = ~c;
  initial begin
    a = 1'b0;
    #1 a = 1'b1;
    #1 $display("a=%b b=%b c=%b d=%b", a, b, c, d);
    $finish;
  end
endmodule
