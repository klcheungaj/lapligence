// Clock domains: the turns of members (simb-clocked). Two domains wake on one
// clock edge (a posedge list and a posedge list with an asynchronous reset)
// next to a negedge domain; the named blocks of members are disabled from
// outside while they wait; a member updates a register, a 72-bit register and
// an array cell with an update that leaves them as they are and then, in the
// same turn, one that changes them, between updates of other registers; two
// clocked processes that draw random numbers from equal seeds stay out of the
// domain next to members and draw equal streams.
`timescale 1ns/1ns
module stage(input bit clk, input bit rst, input logic [7:0] d, output logic [7:0] q,
             output logic [7:0] r);
  always_ff @(posedge clk or posedge rst)
    if (rst) q <= 8'd0;
    else q <= d + 8'd1;
  always @(posedge clk) begin : body
    r <= q;
  end
endmodule

module tb;
  bit clk, rst;
  logic [7:0] d = 8'd5, a = 8'd0, b = 8'd0, c = 8'd0;
  logic [7:0] h;
  logic [71:0] w;
  logic en = 1'b0;
  logic [7:0] q1, r1, q2, r2;
  logic [7:0] mem[4];
  int unsigned x1, x2;
  stage s1(clk, rst, d, q1, r1);
  stage s2(clk, rst, q1, q2, r2);
  always @(posedge clk) begin
    a <= d;
    h <= h;
    w <= w;
    b <= a;
    if (en) h <= d + 8'd100;
    if (en) w <= {w[63:0], d};
    mem[d[1:0]] <= mem[d[1:0]];
    if (en) mem[d[1:0]] <= h;
  end
  always begin : wrap
    @(posedge clk) c <= c + 8'd1;
  end
  always @(posedge clk) x1 <= x1 == 0 ? $urandom(17) : $urandom;
  always @(posedge clk) x2 <= x2 == 0 ? $urandom(17) : $urandom;
  always @(h) $display("%0t h=%0d", $time, h);
  always @(w) $display("%0t w=%h", $time, w);
  always @(negedge clk)
    $display("%0t a=%0d b=%0d h=%0d c=%0d q1=%0d r1=%0d q2=%0d r2=%0d mem=%0d,%0d,%0d,%0d same=%0d",
             $time, a, b, h, c, q1, r1, q2, r2, mem[0], mem[1], mem[2], mem[3], x1 == x2);
  initial begin
    #1 rst = 1'b1;
    #1 rst = 1'b0;
    repeat (8) begin
      #5 clk = 1'b1;
      #5 clk = 1'b0;
      d = d + 8'd3;
      en = ~en;
    end
    #3 $finish;
  end
  initial begin
    #12 disable s1.body;
    #10 disable wrap;
    #11 disable tb.s2.body;
  end
endmodule
