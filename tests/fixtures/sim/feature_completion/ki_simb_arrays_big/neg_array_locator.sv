// A locator method copies every element first; on an array above 2^24
// elements it is rejected (LLG_MAX_ARRAY_METHOD_CELLS).
`timescale 1ns / 1ns
module tb;
    bit [7:0] c [0:(1 << 24)];
    int q[$];
    initial q = c.find_index with (item == 8'd3);
endmodule
