`timescale 1ns / 1ns
// Continuous assignments into the cells of unpacked arrays: each is a
// combinational member whose output is the cell it selects at a constant
// index. A reader of one cell wakes only on that cell; a reader through a
// run-time index wakes on any cell of the array.
module stage #(parameter int K = 3) (input logic [7:0] a, output logic [7:0] y);
  logic [7:0] s[K+1];
  assign s[0] = a;
  for (genvar j = 0; j < K; j++) begin : g
    assign s[j+1] = {s[j][6:0], s[j][7]} ^ 8'h5a;
  end
  assign y = s[K];
endmodule

module tb;
  logic [7:0] in[2];
  logic [7:0] out[2];
  logic [71:0] wide[2];
  bit [3:0] two[3];
  logic [7:0] parts[2];
  logic sel;
  logic [7:0] picked;
  int w0, w1, wp;

  stage u0 (.a(in[0]), .y(out[0]));
  stage u1 (.a(in[1]), .y(out[1]));
  assign wide[1] = {out[0], out[1], 56'h0} | {64'h0, in[0]};
  always_comb begin
    two[0] = in[0][3:0];
    two[2] = in[1][3:0];
  end
  assign parts[1][3:0] = in[0][7:4];
  assign picked = out[sel];

  initial begin
    #1;
    forever @(out[0]) w0++;
  end
  initial begin
    #1;
    forever @(out[1]) w1++;
  end
  initial begin
    #1;
    forever @(picked) wp++;
  end

  task automatic show(input int step);
    $display("%0d out %h %h wide %h two %h %h %h parts %h picked %h waits %0d %0d %0d", step,
             out[0], out[1], wide[1], two[0], two[1], two[2], parts[1], picked, w0, w1, wp);
  endtask

  initial begin
    sel = 1'b0;
    in[0] = 8'h01;
    in[1] = 8'h80;
    #2 show(1);
    in[0] = 8'h33;
    #2 show(2);
    in[1] = 8'h0f;
    sel = 1'b1;
    #2 show(3);
    in[1] = 8'h0f;
    #2 show(4);
    $finish;
  end
endmodule
