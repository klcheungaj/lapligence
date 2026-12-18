// Each element of a fixed event array is declared separately; one above 2^24
// elements is rejected (LLG_MAX_EVENT_ARRAY_ELEMENTS).
`timescale 1ns / 1ns
module tb;
    event e [0:(1 << 24)];
    initial ->e[5];
endmodule
