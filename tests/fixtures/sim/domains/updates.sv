// Clock domains: nonblocking assignments of several members to one variable,
// to one array element and to other elements, from the testbench and from
// instances. Each member issues its updates in its own statement order, the
// members in declaration order, so the last declared writer of a target wins.
`timescale 1ns/1ns
module writer #(parameter int ID = 0) (
    input logic clk,
    input logic [3:0] i
);
  always @(posedge clk) begin
    tb.shared <= 8'(ID * 16) + 8'(i);
    tb.mem[i] <= 8'(ID);
  end
endmodule

module tb;
  bit clk;
  logic [3:0] i = 0;
  logic [7:0] shared = 0;
  bit [7:0] w;
  logic [7:0] mem[0:15];
  initial for (int k = 0; k < 16; k++) mem[k] = 8'hff;
  always @(posedge clk) w <= 8'd1;
  always @(posedge clk) begin
    w <= 8'd2;
    w <= 8'd3;
    mem[4'(i + 1)] <= 8'd40 + 8'(i);
  end
  writer #(1) w1 (clk, i);
  always @(posedge clk) begin
    mem[i] <= 8'd99;
    shared <= 8'd7;
  end
  writer #(2) w2 (clk, i);
  always @(w) $display("%0t w=%0d", $time, w);
  always @(posedge clk) $strobe("%0t strobe w=%0d shared=%0d mem[%0d]=%0d mem[%0d]=%0d", $time,
                                w, shared, i, mem[i], 4'(i + 1), mem[4'(i + 1)]);
  initial begin
    repeat (3) begin
      #5 clk = 1'b1;
      #5 clk = 1'b0;
      i = i + 4'd2;
    end
    $finish;
  end
endmodule
