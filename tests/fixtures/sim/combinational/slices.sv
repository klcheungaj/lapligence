`timescale 1ns/1ns
// Members that store slices of one vector from a generate loop, a chain of
// them through instances, and fan-out to readers of one slice, of a nibble,
// of two slices and of the whole vector, with x and z sources.
module lane #(parameter logic [7:0] K = 0) (input logic [7:0] a, output logic [7:0] y);
  assign y = a + K;
endmodule

module tb;
  logic [7:0] src;
  logic [31:0] bus, raw;
  wire [31:0] lanes;
  logic [7:0] hi, lo, sum;
  logic [3:0] nib;
  logic [31:0] whole;
  logic [7:0] hi_seen;

  genvar i;
  for (i = 0; i < 4; i++) begin : g
    localparam logic [7:0] I = i;
    assign bus[i*8 +: 8] = src ^ I;
    assign raw[i*8 +: 8] = src;
    lane #(.K(I)) l (.a(bus[i*8 +: 8]), .y(lanes[i*8 +: 8]));
  end
  assign hi = lanes[31:24];
  assign lo = lanes[7:0];
  assign nib = bus[11:8];
  assign sum = lanes[15:8] + lanes[23:16];
  assign whole = lanes;

  always @(hi) hi_seen = hi;

  task show;
    $display("%0t bus=%h raw=%h lanes=%h hi=%h lo=%h nib=%h sum=%h whole=%h seen=%h",
             $time, bus, raw, lanes, hi, lo, nib, sum, whole, hi_seen);
  endtask

  initial begin
    src = 8'h00;
    #1 show();
    src = 8'h10;
    #1 show();
    src = 8'b0000_1z1x;
    #1 show();
    src = 8'bzzzz_zzzz;
    #1 show();
    src = 8'h0f;
    #1 show();
    $finish;
  end
endmodule
