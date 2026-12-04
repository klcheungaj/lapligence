`timescale 1ns/1ns
// Continuous assignments that read their input port through an alias view
// of one slice of a vector net, with an x and z source.
module dec (input wire [3:0] a, output wire [4:0] y);
  assign y = {1'b0, a} + 5'd1;
endmodule

module tb;
  logic [7:0] src;
  wire [7:0] bus;
  wire [4:0] y0, y1;
  assign bus = src;
  dec u0 (.a(bus[3:0]), .y(y0));
  dec u1 (.a(bus[7:4]), .y(y1));
  initial begin
    src = 8'h21;
    #1 $display("y0=%0d y1=%0d", y0, y1);
    src = 8'h3f;
    #1 $display("y0=%0d y1=%0d", y0, y1);
    src = 8'bz000_x111;
    #1 $display("y0=%b y1=%b", y0, y1);
    $finish;
  end
endmodule
