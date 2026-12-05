`timescale 1ns/1ns
// Nets that keep their resolution beside a net driven in parts: two drivers
// of the same bits, a strength reader, a forced and released part, and a
// weak driver of one part. Each resolves all its drivers (6.6.1, Table 6-2).
module tb;
  logic [3:0] a, b;
  logic ea, eb;
  // Two tri-state drivers of the same bits.
  wire [3:0] bus;
  assign bus = ea ? a : 4'bzzzz;
  assign bus = eb ? b : 4'bzzzz;
  // Parts driven once each, read for strength.
  wire [3:0] shown;
  assign shown[1:0] = a[1:0];
  assign shown[3:2] = eb ? b[3:2] : 2'bzz;
  // Parts driven once each, one part forced and released.
  wire [3:0] forced;
  assign forced[1:0] = a[1:0];
  assign forced[3:2] = b[3:2];
  // A weak driver of one part.
  wire [3:0] soft;
  assign (weak0, weak1) soft[1:0] = a[1:0];
  assign soft[3:2] = b[3:2];
  // A part beside it, driven once each: the reference.
  wire [3:0] plain;
  assign plain[1:0] = a[1:0];
  assign plain[3:2] = b[3:2];

  task show(input string label);
    $display("%0t %s bus=%b shown=%v/%v/%v/%v forced=%b soft=%b plain=%b", $time, label,
             bus, shown[3], shown[2], shown[1], shown[0], forced, soft, plain);
  endtask

  initial begin
    a = 4'b0011;
    b = 4'b0101;
    ea = 1'b1;
    eb = 1'b0;
    #1 show("a drives");
    ea = 1'b0;
    eb = 1'b1;
    #1 show("b drives");
    ea = 1'b1;
    #1 show("both");
    force forced[2] = 1'b0;
    force forced[1:0] = 2'bz1;
    #1 show("forced");
    b = 4'b1010;
    a = 4'b1100;
    #1 show("inputs while forced");
    release forced[2];
    #1 show("one bit released");
    release forced[1:0];
    #1 show("released");
    eb = 1'bx;
    #1 show("unknown enable");
    $finish;
  end
endmodule
