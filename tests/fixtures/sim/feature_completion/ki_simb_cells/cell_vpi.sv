`timescale 1ns/1ns
// simb-cells: a VPI value-change callback on an array cell sees every change
// of the cell, and a put into a cell wakes its readers at a constant and at a
// run-time index (cell_vpi.c).
module tb;
  logic clk = 0;
  always #5 clk = ~clk;
  // Written by element-shadowed nonblocking stores; xs[2] is watched.
  logic [7:0] xs [0:3] = '{default: 8'd0};
  // Written by VPI puts only. Declaration initializers wake no process here
  // and do in some tools, so the readers print from time 1.
  logic [7:0] zs [0:3] = '{default: 8'd0};
  int unsigned rd = 1;
  wire [7:0] zr = zs[rd];

  always_ff @(posedge clk) begin
    xs[0] <= xs[0] + 8'd1;
    for (int i = 1; i < 4; i++) xs[i] <= xs[i-1];
  end
  always @(zs[3]) if ($time != 0) $display("%0t zs[3]=%0d", $time, zs[3]);
  always @(zr) if ($time != 0) $display("%0t zr=%0d", $time, zr);

  initial begin
    #38 rd = 2;
    #20 $finish;
  end
endmodule
