// Decision S07-D7: an index with an X or Z bit is invalid for an unpacked
// array of two-state elements as for any other array: a read returns the
// default of the element type (0 for `bit` and `int`) and a write does
// nothing; a four-state element type reads x. Some simulators read such an
// index with its X and Z bits as 0 and select that element (here `a 22`,
// `b 21`, `c 24`); llg follows the clause.
//
// IEEE 1800-2009 7.4.6 (SystemVerilog-1800-2009.txt L8235-8238): "If an index
// expression is out of the address bounds or if any bit in the address is X
// or Z, then the index shall be invalid. The result of reading from an array
// with an invalid index shall return the default uninitialized value for the
// array element type. Writing to an array with an invalid index shall perform
// no operation."
`timescale 1ns / 1ns
module tb;
  bit [7:0] two8 [0:3];
  logic [7:0] four8 [0:3];
  int ia [4];
  bit [3:0] grid [2][3];
  logic [2:0] idx;
  logic xb = 1'bx;
  logic [1:0] zb = 2'bz1;
  logic [7:0] got;
  initial begin
    for (int i = 0; i < 4; i++) begin
      two8[i] = 8'h21 + 8'(i[1:0]);
      four8[i] = 8'h31 + 8'(i[1:0]);
      ia[i] = 100 + i;
    end
    grid = '{'{4'h1, 4'h2, 4'h3}, '{4'h4, 4'h5, 4'h6}};
    idx = 3'bx01;
    got = two8[idx];
    $display("a %h %h %h", got, two8[idx], four8[idx]);
    idx = 3'b0x0;
    $display("b %h %h", two8[idx], four8[idx]);
    idx = 3'bz11;
    $display("c %h %h %0d", two8[idx], four8[idx], ia[idx]);
    idx = 3'd6;
    $display("d %h %h", two8[idx], four8[idx]);
    $display("e %h %0d", grid[xb][1], grid[1][zb]);
    idx = 3'bx01;
    two8[idx] = 8'hff;
    ia[idx] = -1;
    grid[xb][1] = 4'hf;
    $display("f %h %h %h %h %0d %0d %h %h", two8[0], two8[1], two8[2], two8[3], ia[0], ia[1],
             grid[0][1], grid[1][1]);
    $finish;
  end
endmodule
