`timescale 1ns/1ns
// simb-fanout: a net whose low bits have two drivers (resolved) and whose
// high bits have one, beside a net driven in parts by one driver each.
module tb;
  bit en;
  bit [3:0] x;
  bit [3:0] y;
  wire [7:0] w;
  assign w[3:0] = en ? x : 4'bz;
  assign w[3:0] = en ? 4'bz : y;
  assign w[7:4] = x ^ y;
  wire [7:0] v = w + 8'd1;
  wire [7:0] c;
  assign c[1:0] = x[1:0];
  assign c[1:0] = y[1:0];
  assign c[7:2] = {x, y[3:2]};
  initial begin
    #1 x = 4'h3; y = 4'h5; en = 1'b1;
    #1 $display("%0t w=%b v=%b c=%b", $time, w, v, c);
    en = 1'b0;
    #1 $display("%0t w=%b v=%b c=%b", $time, w, v, c);
    y = 4'ha;
    #1 $display("%0t w=%b v=%b c=%b", $time, w, v, c);
    x = 4'hc;
    y = 4'hc;
    #1 $display("%0t w=%b v=%b c=%b", $time, w, v, c);
    en = 1'b1;
    x = 4'h1;
    #1 $display("%0t w=%b v=%b c=%b", $time, w, v, c);
    $finish;
  end
endmodule
