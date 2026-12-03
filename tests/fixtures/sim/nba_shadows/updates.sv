// Several nonblocking updates of one variable per edge, selects of it, and
// reads before the NBA region. Every target here is written only by the one
// clocked procedure below (and by its declaration initializer).
`timescale 1ns / 1ns
module tb;
  typedef struct packed {
    logic [3:0] hi;
    logic [3:0] lo;
  } pair_t;

  logic clk = 0;
  logic [7:0] d;
  logic [2:0] i;
  logic [3:0] k;
  logic [7:0] q = 8'h00;  // two whole updates per edge
  logic [7:0] r = 8'h00;  // constant part and bit selects
  logic [7:0] s = 8'h00;  // run-time bit selects
  logic [7:0] t = 8'h00;  // indexed part selects
  pair_t p = '0;          // packed members

  always @(posedge clk) begin
    q <= d;
    q <= d + 8'd1;
    r[3:0] <= d[3:0];
    r[7:4] <= ~d[3:0];
    r[1] <= 1'b1;
    s[i] <= 1'b1;
    s[k] <= 1'b1;
    t[i+:2] <= 2'b10;
    t[7-:2] <= d[7:6];
    p.lo <= d[3:0];
    p.hi <= p.lo;
    // Reads before the NBA region see the values before the edge.
    $display("%0t issue: q=%h r=%h s=%h t=%h p=%h", $time, q, r, s, t, p);
    $strobe("%0t strobe: q=%h r=%h s=%h t=%h p=%h", $time, q, r, s, t, p);
  end

  initial begin
    d = 8'h12;
    i = 3'd0;
    k = 4'd2;
    #5 clk = 1;
    #5 clk = 0;
    // An index past the end selects nothing (11.5.1).
    d = 8'hb4;
    i = 3'd5;
    k = 4'd9;
    #5 clk = 1;
    #5 clk = 0;
    // An unknown index selects nothing either.
    d = 8'h56;
    i = 3'd7;
    k = 4'bx01x;
    #5 clk = 1;
    #5 clk = 0;
    $display("%0t final: q=%h r=%h s=%h t=%h p=%h", $time, q, r, s, t, p);
    $finish;
  end
endmodule
