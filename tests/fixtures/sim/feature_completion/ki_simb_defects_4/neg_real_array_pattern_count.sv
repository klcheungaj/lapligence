// Nearest illegal form: an automatic real array in a process initialized
// by a pattern with too few elements (IEEE 1800-2009 10.9.1). See readme.md.
`timescale 1ns/1ps
module tb;
  initial begin
    automatic real ra[3] = '{1.0, 2.0};
    $display("%f", ra[0]);
  end
endmodule
