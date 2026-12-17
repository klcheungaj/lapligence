// Registers that one clocked procedure writes by nonblocking assignments and
// combinational logic reads: continuous assignments, always_comb procedures
// and a cell of an array. Waiters attach to `r1`, a bit of it and the cell
// during the run, a `$monitor` of `r4` runs for three edges, an
// event-controlled nonblocking assignment waits on the clock and `r3` is
// forced for one edge. Time 0 is left out: the waiters print from the first
// edge on.
`timescale 1ns / 1ns
module tb;
  logic clk = 0;
  logic [7:0] r1 = 0, r2 = 8'h80, r3 = 0, r4 = 0;
  logic [7:0] arr[0:3] = '{default: 8'd0};
  logic [7:0] late = 0;
  wire [7:0] n1 = r1 + 8'd1;
  logic [7:0] n2;
  always_comb n2 = r1 ^ r2;
  wire [8:0] n3 = {n1, 1'b0};
  logic [3:0] lo, hi;
  always_comb lo = r4[3:0];
  always_comb hi = r4[7:4];
  wire [7:0] n4 = r3 | 8'h01;
  wire [7:0] a2 = arr[2] + 8'd2;
  int lo_changes = 0, hi_changes = 0;
  always @(lo) if ($time > 0) lo_changes = lo_changes + 1;
  always @(hi) if ($time > 0) hi_changes = hi_changes + 1;

  always #5 clk = ~clk;

  always @(posedge clk) begin
    r1 <= r1 + 8'd1;
    r2 <= {r2[0], r2[7:1]};
    r3 <= r3 + 8'd3;
    r4 <= r4 + 8'd5;
    arr[r1[1:0]] <= r1;
  end

  always @(negedge clk) if ($time > 0)
    $display("%0t n1=%h n2=%h n3=%h n4=%h lo=%h hi=%h a2=%h", $time, n1, n2, n3, n4, lo, hi,
             a2);

  initial begin
    #23;
    repeat (2) begin
      @(r1);
      $display("%0t r1 changed to %h", $time, r1);
    end
  end
  initial begin
    #41;
    wait (r1 == 8'd7);
    $display("%0t r1 reached %h", $time, r1);
  end
  initial begin
    #52;
    @(posedge r1[3]);
    $display("%0t r1[3] rose at %h", $time, r1);
  end
  initial begin
    #63;
    @(arr[2]);
    $display("%0t arr[2] changed to %h", $time, arr[2]);
  end
  initial #66 $monitor("%0t monitor r4=%h", $time, r4);
  initial #96 $monitoroff;
  initial #74 late <= repeat (2) @(posedge clk) r1;
  initial begin
    #141 force r3 = 8'h40;
    #10 release r3;
  end
  initial begin
    #163;
    $display("%0t late=%h lo_changes=%0d hi_changes=%0d", $time, late, lo_changes, hi_changes);
    $finish;
  end
endmodule
