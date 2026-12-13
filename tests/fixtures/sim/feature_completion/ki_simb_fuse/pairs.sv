`timescale 1ns/1ns
// Continuous assignments whose result only one other assignment of the same
// module reads, in several shapes, and waiters that see the outputs change.

// t is read only by the assignment of y.
module chain #(parameter int W = 8) (input logic [W-1:0] x, output logic [W-1:0] y);
  logic [W-1:0] t;
  assign t = x ^ {W{1'b1}};
  assign y = t + 1'b1;
endmodule

// Each intermediate takes its own type: a wider target, a signed one and a
// two-state one, which stores x and z bits as 0.
module conv(input logic [3:0] a, input logic [7:0] b,
            output logic [15:0] y16, output logic [7:0] ys, output logic [7:0] y2);
  logic [15:0] wide_t;
  logic signed [7:0] s_t;
  bit [7:0] two_t;
  assign wide_t = a;
  assign y16 = wide_t << 2;
  assign s_t = $signed(a);
  assign ys = s_t >>> 1;
  assign two_t = b;
  assign y2 = two_t | 8'h01;
endmodule

// Two intermediates read by one assignment, a part select of an
// intermediate, an always_comb reader, and an intermediate with two readers.
module shapes(input logic [7:0] a, input logic [7:0] b,
              output logic [7:0] sum, output logic [3:0] low, output logic [7:0] twice,
              output logic [7:0] r1, output logic [7:0] r2);
  logic [7:0] t1, t2, t3, t4, t5;
  assign t1 = a ^ b;
  assign t2 = a & b;
  assign sum = t1 + t2;
  assign t3 = a - b;
  assign low = t3[5:2];
  assign t4 = a | b;
  always_comb twice = t4 << 1;
  assign t5 = ~a;
  assign r1 = t5 + 8'd1;
  assign r2 = t5 - 8'd1;
endmodule

// y and w are computed at the same level of the logic.
module order(input logic [7:0] x, input logic [7:0] z, output logic [7:0] y, output logic [7:0] w);
  logic [7:0] t, u;
  assign t = x ^ 8'h5a;
  assign y = t + 8'd1;
  assign u = z | 8'h01;
  assign w = u ^ z;
endmodule

// A net intermediate, and a reader that also reads another assignment's
// result.
module nets(input logic [7:0] x, input logic [7:0] z, output wire [7:0] y, output wire [7:0] v);
  wire [7:0] t;
  wire [7:0] u, k;
  assign t = x ^ 8'h33;
  assign y = t - 8'd1;
  assign u = x + z;
  assign k = z << 1;
  assign v = u ^ k;
endmodule

// The reader is declared before the intermediate.
module late(input logic [7:0] x, output logic [7:0] y);
  logic [7:0] t;
  assign y = t + 8'd3;
  assign t = x ^ 8'h0f;
endmodule

module tb;
  logic [7:0] x8, z8;
  logic [71:0] x72;
  logic [3:0] a4;
  logic [7:0] b8;
  wire [7:0] y8a, y8b, ylate;
  wire [71:0] y72;
  wire [15:0] c16;
  wire [7:0] cs, c2;
  wire [7:0] sum, twice, r1, r2;
  wire [3:0] low;
  wire [7:0] oy, ow;
  wire [7:0] ny, nv;
  wire [7:0] gy [0:2];

  chain #(8) c8a(.x(x8), .y(y8a));
  chain #(8) c8b(.x(z8), .y(y8b));
  chain #(72) c72(.x(x72), .y(y72));
  conv cv(.a(a4), .b(b8), .y16(c16), .ys(cs), .y2(c2));
  shapes sh(.a(x8), .b(z8), .sum(sum), .low(low), .twice(twice), .r1(r1), .r2(r2));
  order od(.x(x8), .z(z8), .y(oy), .w(ow));
  late lt(.x(z8), .y(ylate));
  nets nt(.x(x8), .z(z8), .y(ny), .v(nv));

  genvar i;
  for (i = 0; i < 3; i++) begin : g
    logic [7:0] t;
    assign t = x8 + 8'(i);
    assign gy[i] = t ^ z8;
  end

  int changes_y, changes_w;
  always @(oy) changes_y++;
  always @(ow) changes_w++;
  always @(y8a) $display("%0t y8a %h", $time, y8a);
  always @(ylate) $display("%0t ylate %h", $time, ylate);

  task automatic show(input string tag);
    $display("%s %0t: %h %h %h | %h %h %h | %h %h %h %h %h %h | %h %h %h %h | %h | %h %h",
             tag, $time, y8a, y8b, y72, c16, cs, c2, sum, low, twice, r1, r2, ylate,
             gy[0], gy[1], gy[2], oy, ow, ny, nv);
  endtask

  initial begin
    // x72, a4 and b8 stay x until the second step.
    x8 = 8'h12;
    z8 = 8'h34;
    #1 show("s1");
    x72 = 72'h12_3456_789a_bcde_f012;
    a4 = 4'b1010;
    b8 = 8'b10zx_01x1;
    #1 show("s2");
    // y and w change at one level: x first, then z.
    x8 = 8'h40;
    z8 = 8'h41;
    #1 show("s3");
    // z first, then x.
    z8 = 8'h07;
    x8 = 8'h99;
    #1 show("s4");
    // A pulse within one process turn changes nothing.
    x8 = 8'h00;
    x8 = 8'h99;
    #1 show("s5");
    // Values that change t but not y: the same y.
    a4 = 4'b0111;
    b8 = 8'hfe;
    x72 = ~x72;
    #1 show("s6");
    x8 = 8'hxx;
    z8 = 8'h0z;
    #1 show("s7");
    $display("changes y %0d w %0d", changes_y, changes_w);
    $finish;
  end
endmodule
