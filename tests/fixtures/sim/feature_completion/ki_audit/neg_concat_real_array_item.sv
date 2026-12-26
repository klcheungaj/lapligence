// Remaining items of unpacked array concatenations: a slice at a run-time
// position of a fixed array of reals as an item (a whole array and a constant
// slice are items that work, `ki_simb_defects_16`).
module tb;
  real r[2] = '{1.0, 2.0};
  real q[$];
  int k = 0;
  initial begin
    q = {r[k+:1], 3.0};
    $display("%p", q);
  end
endmodule
