// A dumped scope leaves out an array above 2^24 cells, with a warning, and
// dumps the rest (LLG_MAX_WAVE_ARRAY_CELLS).
`timescale 1ns / 1ns
module tb;
    bit [7:0] big [0:(1 << 24)];
    bit [7:0] few [0:3];
    logic [3:0] count = 0;
    initial begin
        $dumpfile("huge_dump_scope.vcd");
        $dumpvars(0, tb);
        big[1 << 24] = 8'd9;
        few[2] = 8'd5;
        #1 count = 4'd3;
        #1 $display("%0d %0d %0d", big[1 << 24], few[2], count);
        $finish;
    end
endmodule
