`timescale 1ns/1ns
// Two outputs computed at the same level of the logic, y through an
// intermediate only y's assignment reads, and processes waiting on each.
// The order of the waiters is llg's (decision T1-D15): the evaluations of one
// level run in the order their inputs changed, and an intermediate's change
// comes after the writes that started the evaluation.
module order(input logic [7:0] x, input logic [7:0] z, output logic [7:0] y, output logic [7:0] w);
  logic [7:0] t, u;
  assign t = x ^ 8'h5a;
  assign y = t + 8'd1;
  assign u = z | 8'h01;
  assign w = u ^ z;
endmodule

module tb;
  logic [7:0] x, z;
  wire [7:0] y, w;

  order od(.x(x), .z(z), .y(y), .w(w));

  always @(y) $display("%0t y %h", $time, y);
  always @(w) $display("%0t w %h", $time, w);

  initial begin
    x = 8'h12;
    z = 8'h34;
    // x, then z: w's evaluation is queued at z's write, y's at t's change.
    #1 x = 8'h40;
    z = 8'h43;
    // z, then x.
    #1 z = 8'h06;
    x = 8'h99;
    // x alone, and z alone.
    #1 x = 8'h01;
    #1 z = 8'h11;
    // x and z twice in one turn.
    #1 x = 8'h02;
    z = 8'h21;
    x = 8'h03;
    z = 8'h31;
    #1 $finish;
  end
endmodule
