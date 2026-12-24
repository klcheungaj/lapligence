// Cells of fixed arrays that pending ranges cover (row patterns and a row
// copy) read through walks that do not store them: a $writememh of an
// 8192-cell array (read back with $readmemh), a row sum, a stream of a row
// with a `with` range, equality and reverse. With +walk, two rows of
// 2^24 cells of a 2^26-cell array are reversed: the cells of a uniform row
// read their range value and are never stored, which the suite checks under
// an address-space limit far below what storing each cell needs.
`timescale 1ns / 1ns
module tb;
    int m [4][2048];
    int back [4][2048];
    int big [4][1 << 24];
    bit [127:0] s;
    initial begin
        for (int k = 0; k < 4; k += 1) m[k] = '{default: k + 1};
        m[2][7] = 100;
        m[3] = m[2];
        $writememh("range_reads.mem", m);
        $readmemh("range_reads.mem", back);
        $display("back %0d %0d %0d %0d", back[0][0], back[2][7], back[3][7], back[3][2047]);
        $display("row %0d %0d sum %0d", m[3][7], m[3][8], m[3].sum());
        s = {>>{m[3] with [5 +: 4]}};
        $display("stream %h", s);
        $display("eq %b %b", m[2] == m[3], m[1] == m[2]);
        m[3].reverse();
        $display("rev %0d %0d", m[3][2047 - 7], m[3][0]);
        if ($test$plusargs("walk")) begin
            for (int k = 0; k < 4; k += 1) big[k] = '{default: k + 1};
            big[1].reverse();
            big[2].reverse();
            $display("walk %0d %0d %0d", big[1][0], big[2][(1 << 24) - 1], big[2].sum());
        end
        $finish;
    end
endmodule
