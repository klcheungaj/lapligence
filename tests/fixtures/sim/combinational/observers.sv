`timescale 1ns/1ns
// Combinational members under a monitor, a strobe and force/release of a
// member's variable (y) and of a member's net (x).
module tb;
  logic a;
  wire x = ~a;
  logic y;
  always_comb y = x;
  wire z = y ^ a;

  initial $monitor("%0t a=%b x=%b y=%b z=%b", $time, a, x, y, z);
  initial begin
    a = 1'b0;
    #5 a = 1'b1;
    #5 force y = 1'b1;
    #5 release y;
    #1 $display("%0t y=%b x=%b", $time, y, x);
    #4 a = 1'b0;
    #5 a = 1'b1;
    #5 force x = 1'b1;
    #5 a = 1'b0;
    #5 a = 1'b1;
    #5 release x;
    $strobe("strobe %0t x=%b y=%b z=%b", $time, x, y, z);
    #5 $finish;
  end
endmodule
