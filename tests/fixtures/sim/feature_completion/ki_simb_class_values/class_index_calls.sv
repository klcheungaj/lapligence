`timescale 1ns / 1ps
// Loops with an int index into arrays of narrow cells, out-of-range and
// unknown indices, and functions with narrow arguments and results called
// from one module body shared by three instances. See readme.md.
module unit #(parameter int K = 1) (input logic clk, input logic [15:0] din,
                                    output logic [15:0] dout, output logic [7:0] peek);
  logic [7:0] mem[0:7];

  function automatic logic [7:0] mix(input logic [7:0] a, input logic signed [3:0] b);
    logic [7:0] t;
    t = a + $unsigned(8'(b));
    return (t ^ K[7:0]) + K[7:0];
  endfunction

  function automatic logic signed [11:0] widen(input logic signed [5:0] v);
    return v * 12'sd3;
  endfunction

  always @(posedge clk)
    for (int i = 0; i < 8; i++) mem[i] <= mix(din[7:0] + i[7:0], $signed(din[11:8]));

  // Starts after time 0, as the display in tb does.
  initial begin : sum
    logic [15:0] acc;
    logic [7:0] seen;
    #1;
    forever begin
      @(negedge clk);
      acc = 16'd0;
      seen = 8'd0;
      for (int i = -1; i < 9; i++) begin
        if (i >= 0 && i < 8) acc = acc + {8'd0, mem[i]};
        if (mem[i] === 8'bx) seen = seen + 8'd1;
      end
      dout = acc ^ $unsigned(16'(widen($signed(din[5:0]))));
      peek = mem[din[14:12]] ^ seen;
    end
  end
endmodule

module tb;
  logic clk = 1'b0;
  logic [15:0] din = 16'h0;
  wire [15:0] d1, d2, d3;
  wire [7:0] p1, p2, p3;

  unit #(1) u1 (clk, din, d1, p1);
  unit #(2) u2 (clk, din, d2, p2);
  unit #(1) u3 (clk, ~din, d3, p3);

  always #5 clk = ~clk;

  // Starts after time 0: whether the declaration initializer of clk is an
  // edge at time 0 is not what this source checks.
  initial begin
    #1;
    forever begin
      @(negedge clk);
      #1;
      $display("%0t d1=%h d2=%h d3=%h p1=%b p2=%b p3=%b", $time, d1, d2, d3, p1, p2, p3);
    end
  end

  initial begin
    #2 din = 16'h1234;
    #10 din = 16'hffff;
    #10 din = 16'h7x0x;
    #10 din = 16'h00z1;
    #10 din = 16'h8001;
    #10 din = 16'h4c3f;
    #10 $finish;
  end
endmodule
