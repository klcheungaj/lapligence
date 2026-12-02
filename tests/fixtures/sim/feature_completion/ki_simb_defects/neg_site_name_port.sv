`timescale 1ns / 1ps
// Two output ports drive bits 3:2 of variable `v`: an error (IEEE 1800-2009
// 6.5, 23.3.3.2) that names the other writer as a port. See readme.md.
module drv (output logic [3:0] y);
  assign y = 4'h5;
endmodule
module tb;
  logic [7:0] v;
  drv d1 (.y(v[3:0]));
  drv d2 (.y(v[5:2]));
  initial begin
    #1 $display("%h", v);
    $finish;
  end
endmodule
