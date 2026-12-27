// Clock domain members whose turns read no storage: a constant update and a
// call of a function whose arguments are all defaults. They may skip their
// idle turns and name empty read sets, the only read sets of the model.
`timescale 1ns/1ns
module tb;
  bit clk;
  logic [7:0] q, r;

  function automatic logic [7:0] f(input logic [7:0] a = 8'd3, input logic [7:0] b = a + 8'd1);
    return a * 8'd10 + b;
  endfunction

  always #5 clk = ~clk;
  always @(posedge clk) q <= 8'd7;
  always @(posedge clk) r <= f();

  initial begin
    #1 $display("%0t q=%0d r=%0d", $time, q === 8'bx, r === 8'bx);
    #11 $display("%0t q=%0d r=%0d", $time, q, r);
    #40 $display("%0t q=%0d r=%0d", $time, q, r);
    $finish;
  end
endmodule
