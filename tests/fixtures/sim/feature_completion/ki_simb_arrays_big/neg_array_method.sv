// Array methods other than the reductions take every element; on an array
// above 2^24 elements they are rejected (LLG_MAX_ARRAY_METHOD_CELLS).
`timescale 1ns / 1ns
module tb;
    bit [7:0] c [0:(1 << 24)];
    initial c.sort();
endmodule
