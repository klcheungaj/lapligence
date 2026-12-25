// Remaining items of unpacked array concatenations: a slice of a fixed array
// of reals assigned to a queue (the whole array copies, `ki_simb_defects_15`).
module tb;
  real r3[3] = '{1.0, 2.0, 3.0};
  real rq[$];
  initial begin
    rq = r3[0:1];
    $display("%p", rq);
  end
endmodule
