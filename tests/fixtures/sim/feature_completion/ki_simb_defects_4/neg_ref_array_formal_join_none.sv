// Nearest illegal form: a fork-join_none branch naming a `ref` array formal
// of its task (IEEE 1800-2009 9.3.2). See readme.md.
`timescale 1ns/1ps
module tb;
  task automatic t(ref real ra[2]);
    fork
      #1 $display("ref %f", ra[1]);
    join_none
  endtask
  real r[2];
  initial begin
    t(r);
    #2 $finish;
  end
endmodule
