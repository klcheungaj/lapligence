`timescale 1ns / 1ns
// A part-select bound with unknown bits leaves the width of the select
// undetermined, so the select is rejected (IEEE 1800-2009 11.5.1: both
// bounds "shall be constant integer expressions"). See readme.md.
module tb;
    localparam logic [2:0] UBASE = 3'b1z0;
    wire [7:0] p;
    assign p[UBASE:1] = 2'b11;
    assign p[0] = 1'b0;
    initial #1 $display("p=%b", p);
endmodule
