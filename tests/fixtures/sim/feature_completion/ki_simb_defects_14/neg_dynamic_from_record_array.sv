// A dynamic array of records from a fixed array of records (SV 7.6) is an
// element copy llg does not support yet; it is rejected as such, not as a
// bit-stream cast.
`timescale 1ns/1ns
module tb;
  typedef struct { int a; byte b; } p_t;
  p_t arr[2];
  p_t d[];
  initial begin
    arr[0].a = 1;
    d = arr;
    $display("%0d", d.size());
  end
endmodule
