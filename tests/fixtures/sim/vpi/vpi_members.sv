// Combinational members under VPI (vpi_members.c): a value-change callback on
// the output of a chain through an instance, value reads of what members
// store (slices of one vector from a generate loop, the chain's output, a
// variable a continuous assignment drives), a put into a member's input, and
// a force and a release through VPI of the variable.
`timescale 1ns/1ns
module stage(input logic [3:0] a, output logic [3:0] y);
  assign y = a + 4'd1;
endmodule

module tb;
  logic [3:0] src;
  logic [7:0] bus;
  wire [3:0] out;
  logic [3:0] v;
  genvar i;
  for (i = 0; i < 2; i++) begin : g
    localparam logic [3:0] I = i;
    assign bus[i*4 +: 4] = src ^ I;
  end
  stage s(.a(bus[3:0]), .y(out));
  assign v = out & bus[7:4];
  initial begin
    src = 4'h0;
    #5 src = 4'h3;
    #5 src = 4'bx0z1;
    #5 src = 4'h6;
    #10 $finish;
  end
endmodule
