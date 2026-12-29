`timescale 1ns/1ns
// simb-fanout: a signal read whole and in part by continuous assignments,
// whose value-change callback a system task registers between two writes
// of one turn (reader_vpi.c).
module tb;
  bit [7:0] s;
  wire [7:0] whole = s + 8'd1;
  wire [3:0] low = s[3:0];
  wire [7:0] both = whole ^ {low, low};
  int n_whole, n_low, n_both;
  always @(whole) if ($time > 0) n_whole = n_whole + 1;
  always @(low) if ($time > 0) n_low = n_low + 1;
  always @(both) if ($time > 0) n_both = n_both + 1;
  initial begin
    #1 s = 8'h01;
    #1 s = 8'h02; $watch_s; s = 8'h03;
    #1 s = 8'h13;
    #1 s = 8'h13;
    #1 s = 8'h24; s = 8'h25;
    #1 s = 8'h35; s = 8'h25;
    #1 $display("%0t s=%h whole=%h low=%h both=%h n=%0d,%0d,%0d", $time, s, whole, low, both,
                n_whole, n_low, n_both);
    $finish;
  end
endmodule
