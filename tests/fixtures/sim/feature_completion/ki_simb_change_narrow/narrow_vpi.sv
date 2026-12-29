`timescale 1ns/1ns
// simb-change-narrow: a narrow signal read by a member, whose value-change
// callback is registered by a system task between two writes of one turn
// (narrow_vpi.c).
module tb;
  bit [7:0] s;
  bit [7:0] t;
  int nt;
  assign t = s + 8'd1;
  always @(t) if ($time > 0) nt = nt + 1;
  initial begin
    #1 s = 8'd1;
    #1 s = 8'd2; $watch_s; s = 8'd3;
    #1 s = 8'd4;
    #1 s = 8'd5; s = 8'd6;
    #1 $display("%0t s=%0d t=%0d nt=%0d", $time, s, t, nt);
    $finish;
  end
endmodule
