// Cells of one array of nets with different drivers and readers: a narrower
// continuous assignment, two part drivers, a net and a variable output port,
// a signed input port, a forced cell, a cell whose strength is shown and an
// undriven cell.
`timescale 1ns / 1ns
module pass_wire(input wire [7:0] i, output wire [7:0] o);
  assign o = i + 8'd1;
endmodule

module pass_var(input wire [7:0] i, output logic [7:0] o);
  always_comb o = i ^ 8'h5a;
endmodule

module pass_signed(input wire signed [7:0] i, output logic signed [8:0] o);
  always_comb o = i >>> 1;
endmodule

module tb;
  logic [7:0] s = 8'd3;
  wire [7:0] y[8];
  logic signed [8:0] sh;
  assign y[0] = s[3:0];
  assign y[1][3:0] = s[7:4];
  assign y[1][7:4] = s[3:0];
  pass_wire pw(.i(y[0]), .o(y[2]));
  pass_var pv(.i(y[2]), .o(y[3]));
  assign y[4] = y[3] + y[1];
  pass_signed ps(.i(y[4]), .o(sh));
  assign y[5] = ~y[4];
  assign y[6] = y[5] & 8'h0f;
  always @(y[3]) $display("t=%0t y3=%h", $time, y[3]);
  task automatic show;
    $display("t=%0t y=%h %h %h %h %h %h %h %h sh=%h", $time, y[0], y[1], y[2], y[3], y[4], y[5],
             y[6], y[7], sh);
  endtask
  initial begin
    #1 show();
    s = 8'hc4;
    #1 show();
    $display("strength %v %v", y[6][0], y[6][7]);
    force y[5] = 8'h11;
    #1 show();
    release y[5];
    #1 show();
    for (int k = 0; k < 8; k++) $display("y[%0d]=%h", k, y[k]);
    $finish;
  end
endmodule
