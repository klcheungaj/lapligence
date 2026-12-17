`timescale 1ns/1ns
// Net-array cells that hold a plain wire's value: readers reach a cell by name
// (an output port the child reads back) and through its array (element reads
// with constant indices). Each cell's writer keeps its own evaluation, so
// every reader sees the cell change.
module stage(input logic [7:0] a, output wire [7:0] o, output wire [7:0] t);
  assign o = a + 8'd1;
  assign t = o ^ 8'h03;
endmodule

module cascade(input logic clk, input logic [7:0] d, output logic [7:0] q);
  wire [7:0] p_w [3];
  for (genvar j = 0; j < 3; j++) begin : gen_pos
    logic [7:0] p_q = 8'd0;
    wire [7:0] p_in;
    always_ff @(posedge clk) p_q <= p_in + d;
    assign p_w[j] = p_q;
    if (j == 0) begin : gen_p0
      assign p_in = 8'd0;
    end else begin : gen_pj
      assign p_in = p_w[j-1];
    end
  end
  assign q = p_w[2];
endmodule

module tb;
  logic clk = 1'b0;
  logic [7:0] a = 8'd0;
  logic [7:0] b = 8'd0;
  wire [7:0] w [3];
  wire [7:0] t, mixed, q;
  wire [7:0] u = a ^ b;
  stage s (.a(a), .o(w[0]), .t(t));
  assign w[1] = u + 8'd2;
  assign w[2] = w[0] - w[1];
  assign mixed = w[2] ^ t;
  cascade c (.clk(clk), .d(a), .q(q));

  task automatic show(input string tag);
    $display("%s %0t: a=%0d b=%0d w0=%0d w1=%0d w2=%0d t=%0d mixed=%0d q=%0d",
             tag, $time, a, b, w[0], w[1], w[2], t, mixed, q);
  endtask

  initial begin
    #1 show("s1");
    a = 8'd5;
    #1 show("s2");
    b = 8'd9;
    #1 show("s3");
    a = 8'd250;
    b = 8'd3;
    #1 show("s4");
    repeat (4) begin
      #1 clk = 1'b1;
      #1 clk = 1'b0;
      show("c");
    end
    a = 8'dx;
    #1 show("s5");
    $finish;
  end
endmodule
