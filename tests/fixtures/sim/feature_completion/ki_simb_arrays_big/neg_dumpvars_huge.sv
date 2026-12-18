// Waveforms dump a fixed array of at most 2^24 cells; naming a larger one in
// `$dumpvars` is rejected (LLG_MAX_WAVE_ARRAY_CELLS).
`timescale 1ns / 1ns
module tb;
    bit [7:0] big [0:(1 << 24)];
    initial begin
        $dumpfile("neg_dumpvars_huge.vcd");
        $dumpvars(1, tb.big);
        big[3] = 8'd1;
    end
endmodule
