// The NBA region writes a variable with a shadow where its first queued
// update of the batch would have been written, between the queued updates
// of array elements and of a variable another procedure updates with a
// delay: the waiters woken by one batch run in the same order as with
// queued updates only. The clock starts at time 1, after every procedure
// waits; the waiters skip time 0.
`timescale 1ns / 1ns
module tb;
  logic clk;
  logic [3:0] a = 4'd0;
  logic [3:0] b = 4'd0;
  logic [3:0] c = 4'd0;
  logic [3:0] m[0:1];
  logic [3:0] late = 4'd0;
  logic [3:0] tmp;

  always @(posedge clk) begin
    a <= a + 4'd1;
    m[0] <= a;
    tmp = b;
    b <= tmp + 4'd1;
    a <= a + 4'd2;
    late <= c;
    c <= b;
    m[1] <= c;
    $display("%0t issued", $time);
  end
  always @(negedge clk) late <= #1 4'd9;

  // Declared against the order of the writes.
  always @(m[1]) if ($time != 0) $display("%0t m1=%0d", $time, m[1]);
  always @(c) if ($time != 0) $display("%0t c=%0d", $time, c);
  always @(late) if ($time != 0) $display("%0t late=%0d", $time, late);
  always @(b) if ($time != 0) $display("%0t b=%0d", $time, b);
  always @(m[0]) if ($time != 0) $display("%0t m0=%0d", $time, m[0]);
  always @(a) if ($time != 0) $display("%0t a=%0d", $time, a);

  initial begin
    m[0] = 4'd0;
    m[1] = 4'd0;
    #1 clk = 0;
    repeat (3) begin
      #4 clk = 1;
      #6 clk = 0;
    end
    #2 $finish;
  end
endmodule
