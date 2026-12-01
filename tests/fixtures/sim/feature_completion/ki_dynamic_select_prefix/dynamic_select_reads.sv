`timescale 1ns / 1ps
// Reads of a constant select below a runtime selector wake on every bit of
// the selector's enclosing prefix (IEEE 1800-2009 11.5.3: the longest static
// prefix of m[i][1] is m), not only on the bits the select names inside one
// element. Expected output and clause quotes: readme.md.
module tb;
  typedef struct packed {
    logic [7:0] hi;
    logic [7:0] lo;
  } pair_t;

  logic [3:0][15:0]     v  = '0;
  logic [2:0][3:0][7:0] m  = '0;
  pair_t [3:0]          ps = '0;
  logic [1:0]           i  = 2'd3;
  logic [1:0]           k  = 2'd0;
  logic [1:0]           j  = 2'd3;
  logic [1:0]           r  = 2'd0;

  wire  [7:0] lo_part  = v[i][7:0];
  wire  [7:0] hi_part  = v[k][15:8];
  wire  [3:0] up_part  = v[i][4+:4];
  wire  [3:0] dn_part  = v[k][11-:4];
  wire  [3:0] row_part = m[1][j][3:0];
  wire  [3:0] col_part = m[r][1][7:4];
  wire  [3:0] mem_part = ps[i].lo[3:0];
  wire        bit_sel  = v[i][9];
  wire  [7:0] fixed    = v[2][7:0];

  logic [7:0] comb_lo;
  logic [7:0] star_hi;
  int         events = 0;
  int         e0;

  always_comb comb_lo = v[i][7:0];
  always @* star_hi = v[k][15:8];
  always @(v[i][7:0]) events++;

  task automatic show(input string tag);
    $display("%s lo=%h hi=%h up=%h dn=%h row=%h col=%h mem=%h bit=%b fixed=%h comb=%h star=%h events=%0d", tag,
             lo_part, hi_part, up_part, dn_part, row_part, col_part, mem_part, bit_sel, fixed, comb_lo, star_hi,
             events - e0);
  endtask

  // Each step after t1 changes one element while the selectors hold, so
  // only that element's bits can wake the readers.
  initial begin
    #1;
    v  = '{16'h0123, 16'h4567, 16'h89ab, 16'hcdef};
    m  = '0;
    ps = '0;
    #1 e0 = events;
    show("t1");
    v[3] = 16'ha6c3;
    #1 show("t2");
    v[0] = 16'h5a00;
    #1 show("t3");
    m[1][3] = 8'h96;
    #1 show("t4");
    m[0][1] = 8'h7e;
    #1 show("t5");
    ps[3] = 16'h1234;
    #1 show("t6");
    v[2] = 16'h00ff;
    #1 show("t7");
    i = 2'd2;
    #1 show("t8");
    $finish;
  end
endmodule
