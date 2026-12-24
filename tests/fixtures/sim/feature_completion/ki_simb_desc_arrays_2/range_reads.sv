// Cells of an 8192-cell array that pending ranges cover (row patterns and a
// row copy) read through the runtime walks that do not store them: a
// $writememh of the array, %p of a row, a stream of a row with a `with`
// range, equality, reverse and a sum.
`timescale 1ns / 1ns
module tb;
    int m [4][2048];
    int r [2048];
    int back [4][2048];
    bit [127:0] s;
    initial begin
        for (int k = 0; k < 4; k += 1) m[k] = '{default: k + 1};
        m[2][7] = 100;
        m[3] = m[2];
        $writememh("range_reads.mem", m);
        $readmemh("range_reads.mem", back);
        $display("back %0d %0d %0d %0d", back[0][0], back[2][7], back[3][7], back[3][2047]);
        r = m[3];
        $display("row %0d %0d sum %0d", r[7], r[8], r.sum());
        s = {>>{r with [5 +: 4]}};
        $display("stream %h", s);
        $display("eq %b %b", m[2] == m[3], m[1] == m[2]);
        r.reverse();
        $display("rev %0d %0d", r[2047 - 7], r[0]);
        $finish;
    end
endmodule
