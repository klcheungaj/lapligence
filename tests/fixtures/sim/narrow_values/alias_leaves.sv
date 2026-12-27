// Reads of ports that are views of parts of resolved nets (a run of one
// net's bits, and bits of two nets), which hold Z where nothing drives them
// and X where two drivers conflict: in short-circuit operators, conditionals,
// joins, selects at run-time indices, wide selects, two-state conversions and
// printed as they are. A model reads such a port's value in place; the
// expected output is the IEEE 1800-2009 result (see readme.md).
module leaf (
    inout wire [3:0] p,
    input logic en,
    input logic [3:0] d,
    input logic go,
    input logic [1:0] k,
    output logic both,
    output logic either,
    output logic [3:0] picked,
    output logic [7:0] joined,
    output logic [1:0] window,
    output int count
);
  assign p = en ? d : 4'bz;
  always_comb begin
    both = go && (p == 4'h3);
    either = !go || p[k];
    picked = go ? p : 4'h5;
    joined = {p, p ^ d};
    window = p[k+:2];
    count = p + 4'd1;
  end
endmodule

module wide_leaf (
    inout wire [69:0] w,
    input logic [69:0] d,
    input logic en,
    input logic [6:0] at,
    output logic [3:0] part,
    output logic bit_at,
    output logic same
);
  assign w = en ? d : 70'bz;
  always_comb begin
    part = w[67:64];
    bit_at = w[at];
    same = w === d;
  end
endmodule

module tb;
  wire [7:0] bus;
  wire [1:0] side;
  wire [71:0] wbus;
  logic en0, en1, go, wen;
  logic [3:0] d0, d1;
  logic [1:0] k;
  logic [69:0] wd;
  logic [6:0] at;
  logic b0, b1, e0, e1, wb, ws;
  logic [3:0] p0, p1, wp;
  logic [7:0] j0, j1;
  logic [1:0] n0, n1;
  int c0, c1;

  assign side = 2'bz1;
  leaf u0 (.p(bus[5:2]), .en(en0), .d(d0), .go(go), .k(k), .both(b0), .either(e0), .picked(p0),
           .joined(j0), .window(n0), .count(c0));
  leaf u1 (.p({bus[1:0], side}), .en(en1), .d(d1), .go(go), .k(k), .both(b1), .either(e1),
           .picked(p1), .joined(j1), .window(n1), .count(c1));
  wide_leaf u2 (.w(wbus[70:1]), .d(wd), .en(wen), .at(at), .part(wp), .bit_at(wb), .same(ws));

  task automatic show(input int step);
    $display("%0d bus=%b u0: %b %b %b %b %b %0d u1: %b %b %b %b %b %0d", step, bus, b0, e0, p0, j0, n0,
             c0, b1, e1, p1, j1, n1, c1);
    $display("%0d wide: %b %b %b %h", step, wp, wb, ws, u2.w[69:64]);
  endtask

  initial begin
    en0 = 1'b0;
    en1 = 1'b0;
    go = 1'b1;
    d0 = 4'h3;
    d1 = 4'h5;
    k = 2'd1;
    wen = 1'b0;
    wd = {6'h2a, 64'h0123_4567_89ab_cdef};
    at = 7'd65;
    #1 show(1);
    en0 = 1'b1;
    wen = 1'b1;
    #1 show(2);
    en1 = 1'b1;
    k = 2'd2;
    at = 7'd3;
    #1 show(3);
    go = 1'b0;
    d1 = 4'h3;
    at = 7'd80;
    #1 show(4);
    go = 1'bx;
    k = 2'bx1;
    #1 show(5);
    $finish;
  end
endmodule
