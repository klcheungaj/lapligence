// A generate loop of 300 one-bit iterations, longer than one group holds, and
// a loop whose iterations drive parts of two vectors. Each result is compared
// with the same function of the whole vectors.
`timescale 1ns / 1ps
module tb;
  logic [299:0] a, b;
  wire  [299:0] w;
  logic [ 39:0] p;
  wire  [ 19:0] lo, hi;

  for (genvar i = 0; i < 300; i++) begin : gen_bit
    assign w[i] = a[i] ^ b[(i+7)%300];
  end
  for (genvar i = 0; i < 20; i++) begin : gen_split
    if (i < 10) begin : gen_lo
      assign lo[2*i+:2] = p[2*i+:2] + 2'd1;
    end else begin : gen_hi
      assign hi[2*(i-10)+:2] = p[2*i+:2] - 2'd1;
    end
  end

  function automatic logic [299:0] expect_w(input logic [299:0] x, input logic [299:0] y);
    logic [299:0] r;
    for (int i = 0; i < 300; i++) begin
      r[i] = x[i] ^ y[(i+7)%300];
    end
    return r;
  endfunction

  initial begin
    for (int unsigned step = 0; step < 6; step++) begin
      a = {10{30'(step * 32'h1357_9bdf)}};
      b = {10{30'(step * 32'h2468_ace1 + 32'd3)}};
      if (step == 4) b[260:250] = 'x;
      p = 40'(64'(step) * 64'h12_3456_789b);
      #1;
      $display("%0d w_ok=%0d ones=%0d lo=%h hi=%h", step, w === expect_w(a, b), $countones(w), lo,
               hi);
    end
    $finish;
  end
endmodule
