`timescale 1ns/1ns
// simb-fanout: nets driven by generate iterations at constant positions, in
// parts and in bits, one driver each, read whole and across the iterations.
module tb;
  bit [15:0] x;
  wire [15:0] p;
  wire [3:0] q;
  for (genvar i = 0; i < 4; i++) begin : g
    assign p[i*4 +: 4] = x[i*4 +: 4] ^ 4'(i);
    assign q[i] = ^x[i*4 +: 4];
  end
  wire [15:0] whole = p + 16'd1;
  wire [7:0] across = p[11:4];
  int n_whole, n_across, n_q;
  always @(whole) if ($time > 0) n_whole = n_whole + 1;
  always @(across) if ($time > 0) n_across = n_across + 1;
  always @(q) if ($time > 0) n_q = n_q + 1;
  initial begin
    #1 x = 16'h0001;
    #1 x = 16'h0011;
    #1 x = 16'h0011;
    #1 x = 16'hf011;
    #1 x = 16'h0f00;
    #1 $display("%0t p=%h q=%b whole=%h across=%h n=%0d,%0d,%0d", $time, p, q, whole, across,
                n_whole, n_across, n_q);
    x = 16'hffff;
    #1 $display("%0t p=%h q=%b whole=%h across=%h", $time, p, q, whole, across);
    $finish;
  end
endmodule
