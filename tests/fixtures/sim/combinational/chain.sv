`timescale 1ns/1ns
// One stage computes ((2 * i + 3) mod 256) ^ 1 through a net declaration
// assignment that calls an automatic function, an always_comb with a default
// assignment, and a continuous assignment.
module stage(input logic [7:0] i, output logic [7:0] o);
  function automatic logic [7:0] twice(input logic [7:0] v);
    return v << 1;
  endfunction
  logic [7:0] m;
  wire [7:0] t = twice(i);
  always_comb begin
    m = 8'd0;
    if (t[0] == 1'b0) m = t + 8'd3;
  end
  assign o = m ^ 8'h01;
endmodule

module tb;
  logic [7:0] a;
  wire [7:0] s1, s2, s3, s4, s5;
  // The last stage is declared first: declaration order is the reverse of
  // the data flow.
  stage u5(.i(s4), .o(s5));
  stage u4(.i(s3), .o(s4));
  stage u3(.i(s2), .o(s3));
  stage u2(.i(s1), .o(s2));
  stage u1(.i(a), .o(s1));
  // Meets the first and the last stage again.
  wire [7:0] r = s5 ^ s1;
  integer changes_s5 = 0, changes_r = 0;
  always @(s5) if ($time > 0) changes_s5 = changes_s5 + 1;
  always @(r) if ($time > 0) changes_r = changes_r + 1;
  initial begin
    a = 8'd0;
    #10 a = 8'd1;
    #10 a = 8'd7;
    #10 a = 8'd128;
    #10 a = 8'd0;
  end
  initial begin
    repeat (5) begin
      #5 $display("%0t s=%0d %0d %0d %0d %0d r=%0d changes=%0d %0d",
                  $time, s1, s2, s3, s4, s5, r, changes_s5, changes_r);
      #5;
    end
    $finish;
  end
endmodule
