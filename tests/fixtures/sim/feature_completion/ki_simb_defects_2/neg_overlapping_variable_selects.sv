`timescale 1ns / 1ns
// Two continuous assignments drive bit 3 of one variable through selects the
// frontend folds ($clog2(W) - 1:0 is 3:0, $clog2(W) +: 2 is 5:4, then
// $clog2(W) - 1 +: 2 is 4:3): a variable takes one continuous assignment per
// bit (IEEE 1800-2009 6.5), so the design is illegal.
module tb;
    localparam int W = 16;
    logic [7:0] v;
    logic [3:0] x = 4'b1010;
    assign v[$clog2(W) - 1:0] = x;
    assign v[$clog2(W) +: 2] = 2'b11;
    assign v[$clog2(W) - 1 +: 2] = 2'b01;
    initial #1 $display("v=%b", v);
endmodule
