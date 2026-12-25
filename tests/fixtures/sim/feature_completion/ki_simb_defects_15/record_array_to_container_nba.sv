// A nonblocking write of a whole fixed array of records of integral members
// or of reals to a dynamic array or queue (decision S07-D5): the source is
// copied when the statement executes and replaces the destination in the NBA
// region.
`timescale 1ns/1ns
module tb;
  typedef struct { int a; byte b; } p_t;
  p_t arr[3];
  p_t d[];
  real r2[2];
  real rq[$];
  logic clk = 1'b0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    d <= arr;
    rq <= r2;
    arr[2].a <= arr[2].a + 1;
    r2[1] <= r2[1] + 0.5;
  end
  initial begin
    arr[2].a = 5;
    r2[1] = 1.25;
    #7 $display("%0d %0d %0d %p", d.size(), d[2].a, arr[2].a, rq);
    #10 $display("%0d %0d %0d %p", d.size(), d[2].a, arr[2].a, rq);
    $finish;
  end
endmodule
