`timescale 1ns/1ns
// Bit ranges of constant cells of net arrays: a copy the testbench reads
// waits on part of a forwarded cell, and `always @*`, an event control on a
// part, `always_comb` and a chain of copies read parts of cells; the source
// takes x and z.
module parts (input logic [31:0] w, output logic [15:0] x1, output logic [7:0] x2,
              output logic [7:0] x3, output logic [15:0] x4);
  wire [31:0] na [0:3];
  assign na[0] = w;
  assign na[1] = w;
  assign na[2] = w;
  assign na[3] = w;
  always @* x1 = na[0][15:0];
  always @(na[1][23:16]) x2 = na[1][23:16];
  always_comb x3 = na[2][31:24];
  wire [15:0] s4;
  assign s4 = na[3][23:8];
  assign x4 = s4;
endmodule

module tb;
  logic [31:0] w;
  wire [31:0] nt [0:1];
  wire [15:0] slot;
  wire [15:0] x1, x4;
  wire [7:0] x2, x3;
  assign nt[0] = ~w;
  assign nt[1] = w;
  assign slot = nt[1][31:16];
  parts u (.w(w), .x1(x1), .x2(x2), .x3(x3), .x4(x4));
  initial begin
    w = 32'h44332211;
    #1 $display("a slot=%h x1=%h x2=%h x3=%h x4=%h", slot, x1, x2, x3, x4);
    w = 32'h8877aa99;
    #1 $display("b slot=%h x1=%h x2=%h x3=%h x4=%h", slot, x1, x2, x3, x4);
    w[23:16] = 8'h5c;
    #1 $display("c slot=%h x1=%h x2=%h x3=%h x4=%h", slot, x1, x2, x3, x4);
    w = 32'hxz00_12z4;
    #1 $display("d slot=%h x1=%h x2=%h x3=%h x4=%h", slot, x1, x2, x3, x4);
    $finish;
  end
endmodule
