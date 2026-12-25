// The VPI catalog lists each element of a fixed event array, which a model
// that keeps it declares separately; one above 2^24 elements is rejected
// there (LLG_MAX_EVENT_ARRAY_ELEMENTS). Without the catalog the elements are
// stored on use (ki_simb_desc_arrays_2), so generation succeeds there.
`timescale 1ns / 1ns
module tb;
    event e [0:(1 << 24)];
    initial ->e[5];
endmodule
