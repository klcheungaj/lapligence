// Clock domains: edges of a four-state clock (IEEE 1800-2009 Table 9-2), of
// the least significant bit of a vector clock, a pulse that returns to the
// old value before the check (T1-D11), and a clock that a nonblocking
// assignment drives. The members count their wakes with nonblocking
// assignments, which $monitor prints once per time step; one member of each
// clock's posedge domain also prints.
`timescale 1ns/1ns
module tb;
  logic clk;
  logic [3:0] vec;
  bit nclk;
  logic [3:0] pos_n = 0, neg_n = 0, any_n = 0, vpos_n = 0, vany_n = 0, n = 0;
  always @(posedge clk) pos_n <= pos_n + 4'd1;
  always @(posedge clk) $display("%0t pos clk=%b", $time, clk);
  always @(negedge clk) neg_n <= neg_n + 4'd1;
  always @(clk) any_n <= any_n + 4'd1;
  always @(posedge vec) vpos_n <= vpos_n + 4'd1;
  always @(vec) vany_n <= vany_n + 4'd1;
  always @(posedge nclk) begin
    n <= n + 4'd1;
    $display("%0t nclk n=%0d", $time, n);
  end
  always @(posedge nclk) $display("%0t nclk2 n=%0d", $time, n);
  initial begin
    $monitor("%0t clk=%b pos=%0d neg=%0d any=%0d vec=%b vpos=%0d vany=%0d nclk=%b n=%0d",
             $time, clk, pos_n, neg_n, any_n, vec, vpos_n, vany_n, nclk, n);
    #1 clk = 1'b0;
    #1 clk = 1'bx;
    #1 clk = 1'b1;
    #1 clk = 1'bz;
    #1 clk = 1'b0;
    #1 clk = 1'bz;
    #1 clk = 1'b1;
    #1 clk = 1'bx;
    #1 clk = 1'b0;
    #1 begin
      clk = 1'b1;
      clk = 1'b0;
    end
    #1 vec = 4'b0000;
    #1 vec = 4'b0010;
    #1 vec = 4'b0011;
    #1 vec = 4'b1011;
    #1 vec = 4'bx010;
    #1 vec = 4'b0001;
    #1 vec = 4'b000z;
    #6 $finish;
  end
  initial begin
    #18;
    repeat (4) #1 nclk <= ~nclk;
  end
endmodule
