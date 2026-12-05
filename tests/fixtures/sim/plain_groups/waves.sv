`timescale 1ns/1ns
// A net driven in parts, and the input port of a child that reads a slice of
// it, in a waveform the design dumps and in a $monitor report.
module child (input wire [3:0] i, output wire [3:0] o);
  assign o = ~i;
endmodule

module tb;
  reg [3:0] a, b;
  wire [7:0] bus;
  assign bus[3:0] = a;
  assign bus[7:4] = b;
  wire [3:0] inv;
  child u (.i(bus[5:2]), .o(inv));
  initial begin
    $dumpfile("w.vcd");
    $dumpvars(0, tb);
    $monitor("%0t bus=%b u.i=%b inv=%b", $time, bus, u.i, inv);
    a = 4'h0;
    b = 4'h0;
    #1 a = 4'h5;
    #1 b = 4'bzzzz;
    #1 a = 4'bxxxx;
    #1 b = 4'h3;
    #1 $finish;
  end
endmodule
