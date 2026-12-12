// Clock domains: a member's step budget. The member's loop charges four steps
// per turn and the end of each turn one more; two posedges of the clock in one
// time step make two turns there, and with a process step limit of 8 the
// second turn's loop passes it.
`timescale 1ns/1ns
module tb;
  bit clk;
  logic [7:0] acc = 8'd0;
  always @(posedge clk) begin
    for (int k = 0; k < 4; k++) acc <= acc + 8'd1;
    $display("%0t turn acc=%0d", $time, acc);
  end
  initial begin
    #5 clk = 1'b1;
    #5 clk = 1'b0;
    #5 clk = 1'b1;
    #0 clk = 1'b0;
    #0 clk = 1'b1;
    #5 $display("%0t end acc=%0d", $time, acc);
    $finish;
  end
endmodule
