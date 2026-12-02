`timescale 1ns / 1ns
// Continuous assignments to disjoint constant selects of one variable or net
// are one driver per bit range: different longest static prefixes (IEEE
// 1800-2009 6.5), selected through parameters, a genvar and a constant
// system function.
module tb;
    localparam int K = 2;
    localparam int W = 16;
    logic [7:0] v;
    logic [7:0] w;
    wire [7:0] n;
    logic [7:0] x = 8'h96;
    assign v[K] = x[0];
    assign v[K + 3 -: 2] = x[2:1];
    assign v[K + 4 +: 2] = x[4:3];
    for (genvar g = 0; g < 2; g++) begin : gen
        assign w[g] = x[g];
        assign n[2 * g +: 2] = x[2 * g + 4 +: 2];
    end
    assign w[$clog2(W) +: 4] = x[7:4];
    assign n[7:$clog2(W)] = 4'b1100;
    initial #1 $display("v=%b w=%b n=%b", v, w, n);
endmodule
