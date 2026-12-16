// Registers that one clocked procedure writes by nonblocking assignments, so
// each has a nonblocking shadow. Some have consumers from the start (a
// continuous assignment reads `mirror`, a cover property is clocked by
// `slow`, a function reads the whole array `lanes`), the others none:
// waiters attach to `count`, a bit of it and a cell of `cells` while the run
// goes on, a late `$monitor` reads another variable, an event-controlled
// nonblocking assignment waits on the clock, and `flag` is forced at the
// end. `quiet` and `div` are read only by the final `$display`.
`timescale 1ns / 1ns
module tb;
  logic clk = 0;
  logic [7:0] count = 0;
  logic [7:0] quiet = 8'h5a;
  logic [7:0] mirror = 0;
  logic [3:0] div = 0;
  logic slow = 0;
  logic [7:0] cells[0:3] = '{default: 8'd0};
  logic [7:0] lanes[0:3] = '{default: 8'd0};
  logic [9:0] total;
  logic [7:0] other = 0;
  logic flag = 0;
  logic [7:0] late = 0;
  wire [7:0] next = mirror + 8'd1;

  function automatic logic [9:0] sum4(input logic [7:0] a[0:3]);
    return 10'(a[0]) + 10'(a[1]) + 10'(a[2]) + 10'(a[3]);
  endfunction

  always #5 clk = ~clk;

  always @(posedge clk) begin
    count <= count + 8'd1;
    quiet <= {quiet[6:0], quiet[7] ^ count[0]};
    mirror <= count;
    div <= div + 4'd1;
    slow <= div[1];
    cells[count[1:0]] <= count;
    lanes[count[1:0]] <= lanes[count[1:0]] + count;
  end

  always_comb total = sum4(lanes);

  cover property (@(posedge slow) !count[0])
    $display("%0t slow rose at an even count", $time);

  initial begin
    #23;
    repeat (3) begin
      @(count);
      $display("%0t count changed to %0d", $time, count);
    end
  end
  initial begin
    #41;
    wait (count == 8'd8);
    $display("%0t count reached %0d", $time, count);
  end
  initial begin
    #57;
    @(posedge count[2]);
    $display("%0t count[2] rose at count %0d", $time, count);
  end
  initial begin
    #33;
    @(cells[2]);
    $display("%0t cells[2] changed to %0d", $time, cells[2]);
  end
  initial begin
    #48 other = 8'd1;
    #30 other = 8'd2;
  end
  initial #44 $monitor("%0t other=%0d", $time, other);
  initial #87 late <= repeat (3) @(posedge clk) count;
  initial begin
    #191 force flag = 1;
    #10 release flag;
  end
  initial begin
    #13 $display("%0t next=%0d total=%0d", $time, next, total);
    #100 $display("%0t next=%0d total=%0d", $time, next, total);
    #100;
    $display("%0t count=%0d quiet=%h mirror=%0d next=%0d div=%0d slow=%b late=%0d flag=%b",
             $time, count, quiet, mirror, next, div, slow, late, flag);
    $display("%0t cells=%0d %0d %0d %0d lanes=%0d %0d %0d %0d total=%0d", $time, cells[0],
             cells[1], cells[2], cells[3], lanes[0], lanes[1], lanes[2], lanes[3], total);
    $finish;
  end
endmodule
