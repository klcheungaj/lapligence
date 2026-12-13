module tb;
  timeunit 1ns;
  timeprecision 1ns;
  logic [7:0] a, b, c, d;
  always_comb b = a + 8'd1;
  always_comb c = b ^ d;
  initial begin
    a = 8'd3;
    $finish;
  end
  initial d = 8'd5;
  final $display("final %0d", c === c);
endmodule
