// Nonblocking updates of unpacked array elements, which keep one static
// shadow per cell: several updates of one element per edge, constant and
// run-time indices, indices out of range or unknown, bit, part and indexed
// part selects of an element, a two-dimensional array, wide and two-state
// elements, and reads before the NBA region. Every array here is written
// only by the one clocked procedure below (and by its declaration
// initializer).
`timescale 1ns / 1ns
module tb;
  logic clk = 0;
  logic [7:0] d;
  int i, j;
  logic [1:0] k;
  logic [7:0] m[0:3] = '{default: 8'h00};      // whole updates
  logic [7:0] s[0:3] = '{default: 8'h00};      // selects of elements
  logic [3:0] w[0:1][0:2] = '{default: 4'h0};  // two dimensions
  logic [71:0] big[0:1] = '{default: '0};      // wide elements
  bit [7:0] two[1:4] = '{default: 8'h00};      // two-state, from index 1

  always @(posedge clk) begin
    m[0] <= d;
    m[i] <= d + 8'd1;
    m[3] <= m[0];
    m[k] <= m[k] ^ 8'hff;
    s[i][0] <= 1'b1;
    s[j][7:4] <= d[3:0];
    s[1][j+:2] <= 2'b11;
    w[i][j] <= d[3:0];
    w[1][2] <= w[0][0];
    big[i[0]] <= {d, big[1][63:0]};
    big[1][71:64] <= ~d;
    two[i+1] <= d;
    two[4] <= two[i+1] + 8'd1;
    // Reads before the NBA region see the values before the edge.
    $display("%0t issue: m=%h %h %h %h s=%h %h %h %h", $time, m[0], m[1], m[2], m[3], s[0],
             s[1], s[2], s[3]);
    $strobe("%0t strobe: m=%h %h %h %h s=%h %h %h %h w=%h %h %h %h %h %h big=%h %h two=%h %h %h %h",
            $time, m[0], m[1], m[2], m[3], s[0], s[1], s[2], s[3], w[0][0], w[0][1], w[0][2],
            w[1][0], w[1][1], w[1][2], big[0], big[1], two[1], two[2], two[3], two[4]);
  end

  initial begin
    // i selects the element m[0] also updates; j is in range.
    d = 8'h12;
    i = 0;
    j = 1;
    k = 2'd2;
    #5 clk = 1;
    #5 clk = 0;
    // i selects another element; j is past the end of s and of w's row,
    // and s[1][j+:2] writes bits 7:6.
    d = 8'hb4;
    i = 2;
    j = 6;
    k = 2'd3;
    #5 clk = 1;
    #5 clk = 0;
    // i is below every range, j makes s[1][j+:2] partly out of range (bit
    // 7 only), and k is unknown: the updates through them write nothing
    // there (7.4.6, 11.5.1).
    d = 8'h56;
    i = -1;
    j = 7;
    k = 2'bx1;
    #5 clk = 1;
    #5 clk = 0;
    // k selects m[0] again: its update is the last of m[0]'s.
    d = 8'h9a;
    i = 1;
    j = 0;
    k = 2'd0;
    #5 clk = 1;
    #5 clk = 0;
    $display("%0t final: m=%h %h %h %h", $time, m[0], m[1], m[2], m[3]);
    $finish;
  end
endmodule
