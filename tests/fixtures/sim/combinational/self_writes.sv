`timescale 1ns/1ns
// A continuous assignment whose function counts its calls in a module
// variable it also reads, and a second assignment reading that count. The
// lines print the calls since the previous line, which leaves out whether
// the assignment is evaluated at time 0.
module tb;
  logic [7:0] a;
  logic [31:0] calls = 0;
  logic [31:0] prior;
  wire [7:0] y;
  wire [31:0] seen;

  function automatic logic [7:0] next(input logic [7:0] v);
    calls = calls + 1;
    return v + 8'd1;
  endfunction

  assign y = next(a);
  assign seen = calls * 10;

  initial begin
    #1 prior = calls;
    a = 8'd1;
    #1 $display("y=%0d new calls=%0d seen=%0d", y, calls - prior, seen == calls * 10);
    prior = calls;
    a = 8'd5;
    #1 $display("y=%0d new calls=%0d seen=%0d", y, calls - prior, seen == calls * 10);
    prior = calls;
    a = 8'd5;
    #1 $display("y=%0d new calls=%0d seen=%0d", y, calls - prior, seen == calls * 10);
    $finish;
  end
endmodule
