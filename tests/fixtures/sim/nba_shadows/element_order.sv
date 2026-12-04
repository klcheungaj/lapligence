// The NBA region writes each array cell with a shadow where the batch's
// first queued update of it would have been written: between the shadow
// of a variable, the queued updates of the elements of an array another
// procedure also writes, and a second update of the same cell through a
// run-time index. Waiters woken by one batch run in the same order as with
// queued updates only. The clock starts at time 1, after every procedure
// waits; the waiters skip time 0.
`timescale 1ns / 1ns
module tb;
  logic clk;
  int i = 1;
  logic [3:0] a = 4'd0;
  logic [3:0] b = 4'd0;
  logic [3:0] m[0:2] = '{default: 4'd0};  // element shadows
  logic [3:0] n[0:1];                     // queued records

  always @(posedge clk) begin
    m[1] <= m[1] + 4'd1;
    n[0] <= n[0] + 4'd1;
    a <= a + 4'd1;
    m[0] <= a;
    m[i] <= m[i] + 4'd2;
    n[1] <= m[2];
    b <= m[0];
    m[2] <= b;
    $display("%0t issued", $time);
  end

  // Declared against the order of the writes; m[1] has two waiters.
  always @(m[2]) if ($time != 0) $display("%0t m2=%0d", $time, m[2]);
  always @(b) if ($time != 0) $display("%0t b=%0d", $time, b);
  always @(n[1]) if ($time != 0) $display("%0t n1=%0d", $time, n[1]);
  always @(m[0]) if ($time != 0) $display("%0t m0=%0d", $time, m[0]);
  always @(a) if ($time != 0) $display("%0t a=%0d", $time, a);
  always @(n[0]) if ($time != 0) $display("%0t n0=%0d", $time, n[0]);
  always @(m[1]) if ($time != 0) $display("%0t m1=%0d (first)", $time, m[1]);
  always @(m[1]) if ($time != 0) $display("%0t m1=%0d (second)", $time, m[1]);

  initial begin
    n[0] = 4'd0;
    n[1] = 4'd0;
    #1 clk = 0;
    repeat (3) begin
      #4 clk = 1;
      #6 clk = 0;
    end
    #2 $finish;
  end
endmodule
