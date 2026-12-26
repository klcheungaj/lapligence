// llg-test-fixture: tests/fixtures/sim/narrow_values/cell_reads.sv
// Whole element reads and leaf conditions. Each lane of the generate loop is
// a body its siblings share, which puts an element read by its words into a
// temporary; a signal, element or local tested as a condition gives its
// truth from its words: true only with a known 1 bit (12.4), so X and Z
// bits alone are false and a selector with no known 1 but an unknown bit
// merges both arms (11.4.11). The two-state array is read only through
// known indices.
`timescale 1ns / 1ns
module tb;
  logic clk = 1'b0;
  logic [7:0] mem8 [0:3];
  bit [7:0] two8 [0:3];
  logic signed [32:0] mem33 [0:3];
  logic [63:0] mem64 [0:3];
  logic mem1 [0:3];
  logic [2:0] idx;
  logic [2:0] tidx;
  logic [3:0] lead;
  logic [3:0] other;
  bit [3:0] two4;

  for (genvar g = 0; g < 2; g++) begin : lane
    logic [7:0] got8;
    logic [7:0] got2;
    logic signed [32:0] got33;
    logic [63:0] got64;
    logic got1;
    logic [7:0] hits = 8'd0;
    always @(posedge clk) begin
      got8 <= mem8[idx + 3'(g)];
      got2 <= two8[tidx + 3'(g)];
      got33 <= mem33[idx + 3'(g)] + 33'sd1;
      got64 <= mem64[idx - 3'(g)];
      got1 <= mem1[idx];
      if (mem8[idx + 3'(g)]) hits <= hits + 8'd1;
      else hits <= hits;
    end
  end

  function automatic logic [3:0] pick(input logic [3:0] sel, input logic [3:0] a);
    logic [3:0] local_sel = sel;
    if (local_sel) return a;
    return ~a;
  endfunction

  task automatic show(input int step);
    logic [3:0] t = lead;
    $display("%0d lead=%b if=%0d and=%0d or=%0d mux=%b loc=%b two=%0d while=%0d", step, lead,
             lead ? 1 : 0, lead && other, lead || other, lead ? 4'b0101 : 4'b0110,
             pick(lead, 4'b0011), two4 ? 1 : 0, count_down(t));
    $display("%0d lane0 %h %h %h %h %b %0d lane1 %h %h %h %h %b %0d", step, lane[0].got8,
             lane[0].got2, lane[0].got33, lane[0].got64, lane[0].got1, lane[0].hits,
             lane[1].got8, lane[1].got2, lane[1].got33, lane[1].got64, lane[1].got1,
             lane[1].hits);
  endtask

  function automatic int count_down(input logic [3:0] v);
    int n = 0;
    while (v && n < 20) begin
      v = v >> 1;
      n++;
    end
    return n;
  endfunction

  initial begin
    for (int i = 0; i < 4; i++) begin
      mem8[i] = 8'h11 * 8'(i + 1);
      two8[i] = 8'h21 + 8'(i);
      mem33[i] = -33'sd5 + 33'(i);
      mem64[i] = 64'hF000_0000_0000_0001 + 64'(i);
      mem1[i] = i[0];
    end
    mem8[2] = 8'b0000_x000;
    mem8[3] = 8'b1z00_0000;
    other = 4'b0001;
    two4 = 4'b0000;
    idx = 3'd0;
    tidx = 3'd0;
    lead = 4'b0010;
    #1 clk = 1'b1;
    #1 clk = 1'b0;
    show(0);
    idx = 3'd1;
    tidx = 3'd1;
    lead = 4'b1x00;
    two4 = 4'b0100;
    #1 clk = 1'b1;
    #1 clk = 1'b0;
    show(1);
    idx = 3'd2;
    tidx = 3'd2;
    lead = 4'bx000;
    other = 4'b0000;
    #1 clk = 1'b1;
    #1 clk = 1'b0;
    show(2);
    idx = 3'd3;
    tidx = 3'd3;
    lead = 4'b0z00;
    other = 4'bxxxx;
    #1 clk = 1'b1;
    #1 clk = 1'b0;
    show(3);
    idx = 3'd5;
    tidx = 3'd5;
    lead = 4'b0000;
    other = 4'b1000;
    #1 clk = 1'b1;
    #1 clk = 1'b0;
    show(4);
    idx = 3'bx01;
    tidx = 3'd6;
    lead = 4'bzzzz;
    #1 clk = 1'b1;
    #1 clk = 1'b0;
    show(5);
    $finish(0);
  end
endmodule
