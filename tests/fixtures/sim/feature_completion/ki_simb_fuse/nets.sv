`timescale 1ns/1ns
// Net intermediates: a plain wire joins the group of its reader; a net of a
// resolving type (tri0, tri1, wand, wor) and a net driven with strengths keep
// their own evaluation, so the reader sees the resolved value. Each input
// drives z on one of its values, which only the resolving net types change.
module nets(input logic sel, input logic d, output logic yp, output logic y0,
            output logic y1, output logic ya, output logic yo, output logic ys);
  wire plain;
  tri0 pulled_down;
  tri1 pulled_up;
  wand anded;
  wor ored;
  wire driven;
  assign plain = sel ? 1'bz : d;
  assign pulled_down = sel ? 1'bz : d;
  assign pulled_up = sel ? 1'bz : d;
  assign anded = sel ? 1'bz : d;
  assign ored = sel ? 1'bz : d;
  assign (weak0, weak1) driven = sel ? 1'bz : d;
  assign yp = plain ^ 1'b1;
  assign y0 = pulled_down ^ 1'b1;
  assign y1 = pulled_up ^ 1'b1;
  assign ya = anded ^ 1'b1;
  assign yo = ored ^ 1'b1;
  assign ys = driven ^ 1'b1;
endmodule

module tb;
  logic sel, d;
  wire yp, y0, y1, ya, yo, ys;

  nets n(.sel(sel), .d(d), .yp(yp), .y0(y0), .y1(y1), .ya(ya), .yo(yo), .ys(ys));

  task automatic show(input string tag);
    $display("%s %0t: sel=%b d=%b | %b %b %b %b %b %b", tag, $time, sel, d, yp, y0, y1, ya, yo, ys);
  endtask

  initial begin
    sel = 1'b0;
    d = 1'b1;
    #1 show("s1");
    sel = 1'b1;
    #1 show("s2");
    d = 1'b0;
    #1 show("s3");
    sel = 1'b0;
    #1 show("s4");
    d = 1'bx;
    #1 show("s5");
    sel = 1'bx;
    #1 show("s6");
    $finish;
  end
endmodule
