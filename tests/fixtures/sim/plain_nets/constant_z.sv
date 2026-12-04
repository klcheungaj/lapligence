// A constant driver with z bits leaves those bits z from the start, so a
// process waiting on a net driven z never wakes; a constant driver without
// z bits drives its value.
module tb;
  wire w;
  assign w = 1'bz;
  wire [3:0] v;
  assign v = 4'b10zz;
  wire k;
  assign k = 1'b0;
  always @(w) $display("%0d woke w=%b", $time, w);
  initial begin
    #1 $display("w=%b v=%b k=%b", w, v, k);
    $finish;
  end
endmodule
