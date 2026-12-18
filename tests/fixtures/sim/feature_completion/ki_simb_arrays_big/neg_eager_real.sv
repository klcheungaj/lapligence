// A real array is allocated whole when the model starts; one above 2^24
// cells is rejected (LLG_MAX_EAGER_ARRAY_CELLS).
`timescale 1ns / 1ns
module tb;
    real r [0:(1 << 24)];
    initial begin
        r[3] = 1.5;
        $display("%f", r[3]);
    end
endmodule
