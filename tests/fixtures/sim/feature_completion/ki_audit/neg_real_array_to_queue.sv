// Remaining items of unpacked array concatenations: a slice of a fixed array
// of reals at a run-time position assigned to a queue (a whole array and a
// constant slice copy, `ki_simb_defects_15`, `ki_simb_defects_16`).
module tb;
  real r3[3] = '{1.0, 2.0, 3.0};
  real rq[$];
  int k = 1;
  initial begin
    rq = r3[k+:2];
    $display("%p", rq);
  end
endmodule
