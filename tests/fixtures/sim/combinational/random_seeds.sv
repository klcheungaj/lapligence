`timescale 1ns/1ns
// A continuous assignment is a static process (Annex P), so its creation
// takes a value from its instance's initialization RNG (18.14.1) whether or
// not it runs as a combinational member: the `initial` behind a member
// assignment draws what the `initial` behind a delayed one draws.
module with_member (input logic [7:0] a, output logic [7:0] y, output int unsigned draw);
  assign y = a + 8'd1;
  initial draw = $urandom;
endmodule

module with_process (input logic [7:0] a, output logic [7:0] y, output int unsigned draw);
  assign #0 y = a + 8'd1;
  initial draw = $urandom;
endmodule

module tb;
  logic [7:0] a = 8'd3;
  wire [7:0] y0, y1;
  int unsigned d0, d1;
  with_member m (.a(a), .y(y0), .draw(d0));
  with_process p (.a(a), .y(y1), .draw(d1));
  initial begin
    #1 if (d0 == d1) $display("y=%0d,%0d draws equal", y0, y1);
    else $display("y=%0d,%0d draws differ", y0, y1);
    $finish;
  end
endmodule
