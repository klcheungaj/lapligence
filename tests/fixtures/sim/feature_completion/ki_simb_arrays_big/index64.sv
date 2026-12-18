// A two-dimensional array of 2^33 cells numbers its cells in 64 bits: the
// cells at linear positions 2^32 and 2^33 - 1 are distinct from the cells at
// their positions modulo 2^32.
`timescale 1ns / 1ns
module tb;
    bit w [0:(1 << 17) - 1][0:(1 << 16) - 1];
    initial begin
        w[65536][0] = 1'b1;
        w[131071][65535] = 1'b1;
        w[0][65535] = 1'b1;
        $display("written %b %b %b", w[65536][0], w[131071][65535], w[0][65535]);
        $display("unwritten %b %b %b", w[0][0], w[65535][65535], w[65536][1]);
        $display("row sums %0d %0d %0d", w[65536].sum() with (int'(item)),
                 w[0].sum() with (int'(item)), w[1].sum() with (int'(item)));
        $finish;
    end
endmodule
