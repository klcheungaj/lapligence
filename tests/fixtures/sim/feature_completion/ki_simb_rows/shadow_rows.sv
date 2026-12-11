`timescale 1ns/1ns
// simb-rows: registers written by nonblocking assignments of one always_ff
// gain and lose waiters while they run. A waiter sees every change while it
// waits and none after; a waiter of another signal never wakes on them.
module tb;
  logic clk = 0;
  logic [7:0] r = 8'd0, other = 8'd0;
  logic [7:0] cells [0:3] = '{default: 8'd0};
  int wakes_r, wakes_c, wakes_o;
  always #5 clk = ~clk;
  always_ff @(posedge clk) begin
    r <= r + 8'd1;
    cells[2] <= r;
    cells[r[1:0]] <= cells[r[1:0]] + 8'd1;
  end
  initial begin
    wakes_r = 0; wakes_c = 0; wakes_o = 0;
  end
  // Starts waiting after two commits and leaves after two wakes.
  initial begin
    #23;
    repeat (2) begin
      @(r) wakes_r = wakes_r + 1;
      $display("%0t first waiter r=%0d", $time, r);
    end
  end
  // Waits on a cell from the middle of the run.
  initial begin
    #37;
    repeat (3) begin
      @(cells[2]) wakes_c = wakes_c + 1;
      $display("%0t cell waiter cells[2]=%0d", $time, cells[2]);
    end
  end
  // Starts waiting on another signal once the first waiter has left.
  initial begin
    #48;
    @(other) wakes_o = wakes_o + 1;
    $display("%0t other waiter other=%0d", $time, other);
    @(r) $display("%0t other waiter then r=%0d", $time, r);
  end
  initial begin
    #71 other = 8'd9;
    #20 $display("%0t r=%0d cells=%0d %0d %0d %0d wakes=%0d %0d %0d", $time, r,
                 cells[0], cells[1], cells[2], cells[3], wakes_r, wakes_c, wakes_o);
    $finish;
  end
endmodule
