`timescale 1ns/1ns
// simb-fanout: a net driven in two constant parts by continuous assignments,
// read whole, in part and across the parts by continuous assignments and
// waited on by processes.
module tb;
  bit [7:0] x;
  bit [7:0] y;
  wire [15:0] n;
  assign n[7:0] = x + 8'd1;
  assign n[15:8] = y ^ 8'h5a;
  wire [15:0] whole = n + 16'd1;
  wire [3:0] low = n[3:0];
  wire [7:0] middle = n[11:4];
  int n_whole, n_low, n_middle;
  always @(whole) if ($time > 0) n_whole = n_whole + 1;
  always @(low) if ($time > 0) n_low = n_low + 1;
  always @(middle) if ($time > 0) n_middle = n_middle + 1;
  initial begin
    #1 x = 8'h01;
    #1 y = 8'h02;
    #1 x = 8'h11;
    #1 x = 8'h11;
    #1 y = 8'h5a;
    #1 x = 8'hff;
    #1 $display("%0t n=%h whole=%h low=%h middle=%h n=%0d,%0d,%0d", $time, n, whole, low, middle,
                n_whole, n_low, n_middle);
    x = 8'h0f;
    y = 8'hf0;
    #1 $display("%0t n=%h whole=%h low=%h middle=%h", $time, n, whole, low, middle);
    $finish;
  end
endmodule
