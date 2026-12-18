// A force released at the start of the run, then registers committed by
// nonblocking assignments and combinational outputs stored by always_comb
// and continuous assignments; later forces of a register, a combinational
// output, a net and a real variable, each released again, with the stores
// around them (IEEE 1800-2009 10.6.2).
`timescale 1ns / 1ns
module tb;
  logic clk = 0;
  logic [7:0] count = 0;
  logic [7:0] acc = 0;
  logic [7:0] sum;
  logic [7:0] twice;
  wire [7:0] inc = count + 8'd1;
  real r = 0.0;
  logic [7:0] probe = 0;

  always #5 clk = ~clk;

  always @(posedge clk) begin
    count <= count + 8'd1;
    acc <= acc + inc;
    r <= r + 1.5;
  end

  always_comb sum = count + acc;
  assign twice = {sum[6:0], 1'b0};

  initial begin
    force count = 8'd100;
    force probe = 8'd7;
    force r = 2.5;
    #0 release count;
    release probe;
    release r;
    $display("%0t start count=%0d probe=%0d r=%0.1f", $time, count, probe, r);
    #42 $display("%0t count=%0d acc=%0d sum=%0d twice=%0d inc=%0d r=%0.1f", $time, count, acc,
                 sum, twice, inc, r);
    force acc = 8'd200;
    #1 $display("%0t forced acc=%0d sum=%0d twice=%0d", $time, acc, sum, twice);
    #20 $display("%0t still forced acc=%0d sum=%0d count=%0d", $time, acc, sum, count);
    release acc;
    $display("%0t released acc=%0d", $time, acc);
    #10 $display("%0t acc=%0d sum=%0d", $time, acc, sum);
    force sum = 8'd3;
    force inc = 8'd50;
    #10 $display("%0t forced sum=%0d twice=%0d inc=%0d acc=%0d", $time, sum, twice, inc, acc);
    release sum;
    release inc;
    #1 $display("%0t released sum=%0d twice=%0d inc=%0d", $time, sum, twice, inc);
    force r = 9.25;
    #10 $display("%0t forced r=%0.2f", $time, r);
    release r;
    #10 $display("%0t count=%0d acc=%0d sum=%0d twice=%0d inc=%0d r=%0.2f", $time, count, acc,
                 sum, twice, inc, r);
    $finish;
  end
endmodule
