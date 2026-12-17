// A write wakes a waiter exactly when it changes some bit of the variable,
// X and Z included (IEEE 1800-2009 9.4.2), for narrow variables written by
// blocking and nonblocking assignments, element writes and run-time copies.
module tb;
  logic [5:0] a;
  logic one;
  logic signed [32:0] s33;
  logic [63:0] q;
  logic [7:0] cells [0:3];
  logic [5:0] src;
  int wa, w1, ws, wq, wc;

  always @(a) wa++;
  always @(one) w1++;
  always @(s33) ws++;
  always @(q) wq++;
  always @(cells[2]) wc++;

  // Blocking writes; the nonblocking ones below fall between them.
  initial begin
    for (int i = 0; i < 4; i++) cells[i] = 8'h00;
    #1 a = 6'bx;
    #1 a = 6'bx;
    #1 a = 6'bz;
    #1 a = 6'bz;
    #1 a = 6'b0;
    #4 src = 6'b1z;
    a = src;
    #1 src = 6'b10_0001;
    a = src;
    a = src;
    #1 one = 1'bx;
    #1 one = 1'bz;
    #1 one = 1'b1;
    #2 s33 = -33'sd1;
    #1 s33 = 33'sh1_ffff_ffff;
    #1 s33 = {1'bx, 32'hffff_ffff};
    #1 s33 = {1'bz, 32'hffff_ffff};
    #1 q = 64'h8000_0000_0000_0000;
    #1 q = 64'h8000_0000_0000_0000;
    #1 q = {1'bx, 63'h0};
    #1 q = {1'bz, 63'h0};
    #3 cells[2] = 8'h00;
    #1 cells[2] = 8'bx;
    #3 cells[1] = 8'hz0;
    cells[2] = cells[1];
    #1 $display("wakes %0d %0d %0d %0d %0d", wa, w1, ws, wq, wc);
    $display("values %b %b %h %h %h", a, one, s33, q, cells[2]);
  end

  initial begin
    #6 a <= 6'b0;
    #1 a <= 6'b1x;
    #1 a <= 6'b1z;
    #6 one <= 1'b1;
    #9 q <= {1'bz, 63'h0};
    #1 q <= 64'hffff_ffff_ffff_ffff;
    #3 cells[2] <= 8'bx;
    #1 cells[2] <= cells[1];
  end
endmodule
