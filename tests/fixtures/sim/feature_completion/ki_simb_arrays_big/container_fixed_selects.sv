// Selects past a fixed-array dimension that follows a container dimension:
// a cell and bits of a fixed-array element of a queue or dynamic array, and
// an element and bits of a queue in a fixed-array element of an associative
// array, read and written with constant and variable indices.
`timescale 1ns / 1ns
module tb;
    logic [7:0] qf[$][3];
    logic [7:0] afq[int][2][$];
    logic [3:0][7:0] df[][2];
    int i, j, k;
    initial begin
        qf.push_back('{8'h01, 8'h02, 8'h03});
        qf.push_back('{8'h11, 8'h12, 8'h13});
        $display("qf[1][2] %h, bit %b, part %b", qf[1][2], qf[1][2][4], qf[1][2][4:1]);
        i = 1; j = 2; k = 0;
        $display("variable bit %b, part %b", qf[i][j][k], qf[i][j][k+:3]);
        qf[1][2][7] = 1'b1;
        qf[i][j - 1][k] = 1'b1;
        qf[0][j][3:0] = 4'hf;
        $display("written %h %h %h, %h %h %h", qf[0][0], qf[0][1], qf[0][2], qf[1][0],
                 qf[1][1], qf[1][2]);
        afq[100][1].push_back(8'h55);
        afq[100][1].push_back(8'h66);
        afq[7][0].push_back(8'h77);
        $display("afq[100][1][1] %h, bit %b", afq[100][1][1], afq[100][1][1][2]);
        afq[100][1][0] = 8'haa;
        afq[100][1][1][0] = 1'b1;
        afq[7][0][0] = afq[7][0][0] + 1;
        $display("written %h %h %h, sizes %0d %0d %0d", afq[100][1][0], afq[100][1][1],
                 afq[7][0][0], afq[100][0].size(), afq[100][1].size(), afq[7][1].size());
        df = new[2];
        df[1][0] = 32'h12345678;
        df[1][0][2] = 8'hee;
        df[1][1][3][0] = 1'b1;
        $display("df %h, byte %h, bit %b, %b", df[1][0], df[1][0][2], df[1][0][1][3],
                 df[1][1][3]);
        $finish;
    end
endmodule
