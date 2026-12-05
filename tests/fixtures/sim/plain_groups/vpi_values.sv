`timescale 1ns/1ns
// Under VPI a net driven in parts stays a net object with one driver per
// part; its value and a value-change callback on it are those of a resolved
// net, and a value put on it holds until one of its drivers changes, which
// gives the net the value of all its drivers again (38.34).
module tb;
  reg [3:0] a, b;
  wire [7:0] bus;
  assign bus[3:0] = a;
  assign bus[7:4] = b;
  wire [7:0] y;
  assign y = ~bus;
  initial begin
    a = 4'h1;
    b = 4'h2;
    #1 $slice_check;
    #1 $display("2 bus=%h y=%h", bus, y);
    a = 4'h3;
    #1 $display("3 bus=%h y=%h", bus, y);
    b = 4'bx01z;
    #1 $display("4 bus=%b y=%b", bus, y);
    $finish;
  end
endmodule
