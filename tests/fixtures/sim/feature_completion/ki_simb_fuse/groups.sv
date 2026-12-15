`timescale 1ns/1ns
// Continuous assignments and always_comb procedures whose intermediates only
// the logic of their own module instance reads: chains and trees, and the
// shapes that keep an intermediate apart. Each step shows every output once
// its inputs have settled.

// ab is read twice, by m and n; cd, m and n once each.
module tree(input logic [7:0] a, input logic [7:0] b, input logic [7:0] c,
            input logic [7:0] d, output logic [7:0] y);
  logic [7:0] ab, cd, m, n;
  assign ab = a ^ b;
  assign cd = c + d;
  assign m = ab & cd;
  assign n = ab | 8'h11;
  assign y = m + n;
endmodule

// A two-state intermediate, which stores x and z bits as 0, and a signed
// one, each read twice.
module types(input logic [7:0] a, input logic [7:0] b, output logic [7:0] y,
             output logic [9:0] w);
  bit [7:0] two;
  logic signed [7:0] s;
  assign two = a + b;
  assign s = $signed(a) >>> 2;
  assign y = two ^ (two >> 1);
  assign w = {s[7], s[7], s};
endmodule

// Nineteen intermediates in a row: more than one group holds, so the chain
// splits into groups whose roots store into intermediates of the next.
module long_chain(input logic [15:0] x, output logic [15:0] y);
  logic [15:0] s1, s2, s3, s4, s5, s6, s7, s8, s9, s10, s11, s12, s13, s14, s15, s16, s17, s18, s19;
  assign s1 = x ^ 16'h1234;
  assign s2 = s1 - 16'd7;
  assign s3 = s2 | 16'h0100;
  assign s4 = s3 ^ (s3 << 1);
  assign s5 = s4 ^ 16'hf0f0;
  assign s6 = s5 - 16'd1;
  assign s7 = s6 & 16'hfeff;
  assign s8 = s7 ^ (s7 << 1);
  assign s9 = s8 + 16'd3;
  assign s10 = s9 ^ 16'h00ff;
  assign s11 = s10 - 16'd7;
  assign s12 = s11 ^ (s11 << 1);
  assign s13 = s12 + 16'h0101;
  assign s14 = s13 ^ 16'hf0f0;
  assign s15 = s14 - 16'd1;
  assign s16 = s15 ^ (s15 << 1);
  assign s17 = s16 + 16'd9;
  assign s18 = s17 + 16'd3;
  assign s19 = s18 ^ 16'h00ff;
  assign y = s19 - 16'd1;
endmodule

// A 100-bit intermediate read twice by an always_comb root.
module wide(input logic [99:0] p, input logic [99:0] q, output logic [99:0] r);
  logic [99:0] pq;
  assign pq = p ^ q;
  always_comb r = pq + (pq >> 3);
endmodule

// Intermediates that stay apart: one read by two outputs' logic, one read by
// an always @* procedure, one an always @* procedure computes (it waits for
// its input's first change), one a second assignment drives too, and one
// behind a delay.
module kept(input logic [7:0] x, input logic [7:0] z, output logic [7:0] y1,
            output logic [7:0] y2, output logic [7:0] y3, output logic [7:0] y4,
            output wire [7:0] y5, output wire [7:0] y6);
  logic [7:0] shared, star_in, star_out;
  wire [7:0] both, late;
  assign shared = x + z;
  assign y1 = shared ^ 8'h0f;
  assign y2 = shared - 8'd1;
  assign star_in = x | 8'h80;
  always @* y3 = star_in + 8'd2;
  always @* star_out = z ^ 8'h55;
  assign y4 = star_out + 8'd1;
  assign both = x;
  assign both = z;
  assign y5 = both;
  assign #1 late = x - z;
  assign y6 = late;
endmodule

module tb;
  logic [7:0] a, b, c, d;
  logic [15:0] x16;
  logic [99:0] p, q;
  wire [7:0] ty, py, y1, y2, y3, y4, y5, y6;
  wire [9:0] pw;
  wire [15:0] cy;
  wire [99:0] r;

  tree tr(.a(a), .b(b), .c(c), .d(d), .y(ty));
  types tp(.a(a), .b(d), .y(py), .w(pw));
  long_chain lc(.x(x16), .y(cy));
  wide wd(.p(p), .q(q), .r(r));
  kept kp(.x(a), .z(c), .y1(y1), .y2(y2), .y3(y3), .y4(y4), .y5(y5), .y6(y6));

  task automatic show(input string tag);
    $display("%s %0t: %h | %h %h | %h | %h | %h %h %h %h %h %h", tag, $time, ty, py, pw, cy, r,
             y1, y2, y3, y4, y5, y6);
  endtask

  initial begin
    // Everything starts x; c and the wide inputs come later.
    a = 8'h12;
    b = 8'h34;
    x16 = 16'h00ff;
    #2 show("s1");
    c = 8'h56;
    d = 8'h78;
    p = {4{25'h1abcdef}};
    q = 100'h0;
    #2 show("s2");
    // Inputs of one group in one process turn, in both orders.
    a = 8'h40;
    d = 8'h41;
    x16 = 16'h8001;
    #2 show("s3");
    d = 8'h07;
    a = 8'h99;
    #2 show("s4");
    // A pulse within one process turn changes nothing.
    b = 8'h00;
    b = 8'h34;
    q = ~q;
    q = 100'h0;
    #2 show("s5");
    // Values that change an intermediate but not the output.
    c = 8'h57;
    d = 8'h77;
    #2 show("s6");
    // x and z bits.
    a = 8'hx0;
    b = 8'h0z;
    x16 = 16'hz0x1;
    p = 100'bx;
    #2 show("s7");
    a = 8'h03;
    b = 8'hf0;
    x16 = 16'h1357;
    p = {100{1'b1}};
    q = 100'h3;
    #2 show("s8");
    $finish;
  end
endmodule
