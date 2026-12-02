`timescale 1ns / 1ps
// Continuous assignments to constant selects of variables: parameter and
// localparam expressions, a genvar, a constant function call, an enumeration
// constant, an array query, an array element and a member of a constant
// element are constant expressions, so each target is legal (IEEE 1800-2009
// 10.2 Table 10-1, 11.2.1, 13.4.3). See readme.md.
module tb;
  parameter int W = 16;
  localparam int K = 2;
  typedef enum logic [2:0] { E0, E1, E2, E3 } e_t;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } p_t;
  function automatic int idx(input int n);
    return n + 1;
  endfunction
  logic [7:0] v1, v2, v4, v5, v6, v7;
  logic [7:0] arr [4];
  p_t s [4];
  logic [7:0] x = 8'h5a;

  assign v1[K] = x[0];
  assign v2[K + 3 -: 2] = x[1:0];
  assign v4[idx(2)] = x[1];
  assign v5[$size(arr) +: 2] = x[1:0];
  assign v6[E3] = x[2];
  assign arr[W / 8] = x;
  assign s[3].lo = x[7:4];
  for (genvar g = 0; g < 2; g++) begin : gen
    assign v7[g] = x[g + 1];
  end

  initial begin
    #1 $display("%b %b %b %b %b %b %h %h", v1, v2, v4, v5, v6, v7, arr[2], s[3]);
    x = 8'ha5;
    #1 $display("%b %b %b %b %b %b %h %h", v1, v2, v4, v5, v6, v7, arr[2], s[3]);
    $finish;
  end
endmodule
