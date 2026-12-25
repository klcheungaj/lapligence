`timescale 1ns/1ns
// Plain nets with ascending, offset and negative ranges driven by constant
// parts, bit selects and indexed parts (both ways) at instance and generate
// positions (the instances' nets `a` and `b` keep their driver slots: a part
// leaves each); constant indices with x or z bits, which write no bit;
// constant parts that leave the net at either end, narrow and wide;
// two-state sources and a two-state output port; cells of a net array driven
// in parts.
module up_a #(parameter int P = 0, parameter int K = 1) (input logic [K-1:0] d, output wire [0:69] o);
  assign o[P +: K] = d;
endmodule
module dn_o #(parameter int P = 0, parameter int K = 1) (input logic [K-1:0] d, output wire [100:4] o);
  assign o[P -: K] = d;
endmodule
module bit_o #(parameter int P = 0) (input logic d, output wire [-3:5] o);
  assign o[P] = d;
endmodule
module two_o (input logic [3:0] d, output bit [3:0] q);
  assign q = d;
endmodule
module tb;
  logic [69:0] s;
  bit [7:0] t;
  wire [0:69] a;
  up_a #(.P(0), .K(7)) u0 (.d(s[6:0]), .o(a));
  up_a #(.P(7), .K(60)) u1 (.d(s[66:7]), .o(a));
  up_a #(.P(67), .K(5)) u2 (.d(s[69:65]), .o(a));
  wire [100:4] b;
  dn_o #(.P(100), .K(33)) d0 (.d(s[32:0]), .o(b));
  dn_o #(.P(67), .K(64)) d1 (.d(s[63:0]), .o(b));
  dn_o #(.P(3), .K(1)) d2 (.d(s[0]), .o(b));
  wire [-3:5] c;
  for (genvar i = -3; i <= 5; i++) begin : gb
    bit_o #(.P(i)) p (.d(s[i + 3]), .o(c));
  end
  wire [0:39] e;
  assign e[0:9] = s[9:0];
  assign e[10:39] = ~s[39:10];
  wire [47:8] f;
  for (genvar i = 0; i < 5; i++) begin : gf
    assign f[8 + 8 * i +: 8] = s[8 * i +: 8] ^ 8'(i);
  end
  wire [0:15] ai, ad;
  for (genvar i = 0; i < 2; i++) begin : ga
    assign ai[8 * i +: 8] = s[8 * i +: 8] + 8'(i);
    assign ad[8 * i + 7 -: 8] = ~s[8 * i + 20 +: 8];
  end
  wire [7:0] xi, xp;
  assign xi[3:0] = s[3:0];
  assign xi[7:4] = s[7:4];
  assign xi[1'bx] = s[9];
  assign xp[3:0] = s[11:8];
  assign xp[7:4] = s[15:12];
  assign xp[4'bz1 +: 2] = s[1:0];
  wire [7:0] lo;
  assign lo[2:-3] = s[5:0];
  assign lo[9:3] = s[12:6];
  wire [99:0] wl;
  assign wl[99:20] = {s[9:0], s[69:0]};
  assign wl[19:-50] = s;
  wire [69:0] wh;
  assign wh[29:0] = s[69:40];
  assign wh[99:30] = s;
  wire [15:0] tw;
  assign tw[7:0] = t;
  assign tw[15:8] = s[7:0] & t;
  wire [7:0] tp;
  two_o p0 (.d(s[3:0]), .q(tp[3:0]));
  two_o p1 (.d(s[7:4]), .q(tp[7:4]));
  wire [7:0] na [0:1];
  assign na[0][3:0] = s[3:0];
  assign na[0][7:4] = s[7:4];
  assign na[1][0] = s[8];
  assign na[1][7:1] = s[15:9];
  wire [69:0] wa [0:1];
  assign wa[0][34:0] = s[34:0];
  assign wa[0][69:35] = s[69:35];
  assign wa[1] = {s[9:0], s[69:10]};
  task show;
    $display("%0t a=%h b=%h c=%b e=%h f=%h", $time, a, b, c, e, f);
    $display("%0t lo=%b wl=%h wh=%h tw=%b tp=%b", $time, lo, wl, wh, tw, tp);
    $display("%0t na=%h %h wa=%h %h ai=%h ad=%h xi=%b xp=%b", $time, na[0], na[1], wa[0], wa[1], ai,
             ad, xi, xp);
  endtask
  initial begin
    #1 show;
    s = 70'h2a_5555_aaaa_1234_5678; t = 8'hc3;
    #1 show;
    s[3] = 1'bx; s[66] = 1'bz; s[40] = 1'bx; s[6] = 1'bz; s[13] = 1'bx;
    #1 show;
    s = ~s; t = ~t;
    #1 show;
    s = '1; t = 8'h00;
    #1 show;
    $finish;
  end
endmodule
