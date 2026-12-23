// A foreach over an element whose fixed level holds queues (`af[3][j, i]`
// of `int af[int][2][$]`) is rejected with its location.
`timescale 1ns/1ns
module tb;
  int af[int][2][$];
  initial begin
    af[3][1].push_back(31);
    foreach (af[3][j, i]) $display("af[3][%0d][%0d]", j, i);
    $finish;
  end
endmodule
