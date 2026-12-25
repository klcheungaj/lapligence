// Pending ranges at scale. With +ranges, 1,000 patterns of 1,600-cell
// subarrays written in a permuted order, then 50,000 patterns of rows inside
// them (each cuts the range of its subarray), a pattern over one whole
// subarray again and a copy of a subarray leave about 100,000 ranges; a
// `foreach` sum and a read of one cell per row follow. With +walk, a
// `foreach` sum and a loop of element reads cover two uniform rows of 2^24
// cells. Without either, a small case of the same reads runs.
`timescale 1ns / 1ns
module tb;
    localparam int A = 1000;
    localparam int B = 100;
    int t [A][B][16];
    int big [2][1 << 24];
    longint s;
    initial begin
        for (int i = A - 1; i >= 0; i -= 1) t[(i * 7919) % A] = '{default: (i * 7919) % A};
        if ($test$plusargs("ranges")) begin
            for (int i = 0; i < A; i += 1)
                for (int j = 1; j < B; j += 2) t[i][j] = '{default: -(i * B + j)};
            t[5][3][2] = -1;
            t[7] = '{default: 7000};
            t[A - 1] = t[A - 2];
            s = 64'sd0;
            foreach (t[i, j, k]) s += longint'(t[i][j][k]);
            $display("sum %0d", s);
            s = 64'sd0;
            for (int i = 0; i < A; i += 1)
                for (int j = 0; j < B; j += 1) s += longint'(t[i][j][(i + j) % 16]);
            $display("reads %0d", s);
            $display("cells %0d %0d %0d %0d %0d", t[5][3][2], t[5][3][3], t[7][3][0], t[A - 1][1][0], t[A - 1][2][0]);
        end
        if ($test$plusargs("walk")) begin
            big[0] = '{default: 3};
            big[1] = '{default: 5};
            big[1][7] = 100;
            s = 64'sd0;
            foreach (big[i, j]) s += longint'(big[i][j]);
            $display("walk sum %0d", s);
            s = 64'sd0;
            for (int j = 0; j < (1 << 24); j += 1) s += longint'(big[0][j] * big[1][j]);
            $display("walk products %0d", s);
        end
        s = 64'sd0;
        for (int i = 0; i < 4; i += 1) s += longint'(t[i][i][i]);
        $display("small %0d %0d", s, big[1][(1 << 24) - 1]);
        $finish;
    end
endmodule
