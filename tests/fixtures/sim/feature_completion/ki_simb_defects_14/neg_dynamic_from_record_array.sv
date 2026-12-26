// A dynamic array of records from a slice at a run-time position of a fixed
// array of records wider than the runtime's largest bit-stream (SV 7.6) is an
// element copy llg does not support yet; it is rejected as such, not as a
// bit-stream cast. A whole array, a constant slice, a row and a subroutine's
// array copy (`ki_simb_defects_15`, `ki_simb_defects_16`).
`timescale 1ns/1ns
module tb;
  typedef struct { int a; byte b; } p_t;
  p_t d[];
  p_t big[100000];
  int k = 1;
  initial begin
    d = big[k+:2];
    $display("%0d", d.size());
  end
endmodule
