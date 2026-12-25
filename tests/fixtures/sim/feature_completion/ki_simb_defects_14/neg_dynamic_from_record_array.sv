// A dynamic array of records from a fixed array of records local to a
// subroutine (SV 7.6) is an element copy llg does not support yet; it is
// rejected as such, not as a bit-stream cast. A module array copies
// (`ki_simb_defects_15`).
`timescale 1ns/1ns
module tb;
  typedef struct { int a; byte b; } p_t;
  p_t d[];
  task automatic t();
    p_t la[2];
    la[0].a = 1;
    d = la;
    $display("%0d", d.size());
  endtask
  initial t();
endmodule
