// A pattern assigned to a row of an array above 2^24 cells, read back,
// compared and folded with and without the index, also through a variable
// row selector that selects no row.
`timescale 1ns / 1ns
module tb;
    typedef logic [3:0] quad_t [0:3];
    bit [7:0] m [0:(1 << 13) - 1][0:(1 << 14) - 1];
    logic [3:0] w [0:3][0:4095][0:3];
    int k;
    initial begin
        m[3] = '{default: 8'd2};
        m[3][5] = 8'd7;
        m[4] = '{0: 8'd5, 16383: 8'd6, default: 8'd1};
        $display("row 3: %0d %0d %0d, row 4: %0d %0d %0d", m[3][4], m[3][5], m[3][16383],
                 m[4][0], m[4][7], m[4][16383]);
        $display("row 3 sum %0d, indexed %0d, index sum %0d", m[3].sum() with (int'(item)),
                 m[3].sum() with ((item == 8'd7) ? item.index : 0),
                 m[3].sum() with (int'(item.index)));
        $display("row 3 xor %0d, row 4 or %0d", m[3].xor() with (item + 8'd1), m[4].or());
        $display("rows equal %b, row 2 empty sum %0d", m[3] == m[4], m[2].sum());
        m[5] = m[3];
        $display("copied equal %b", m[5] == m[3]);
        k = 9000;
        $display("missing row sum %0d, plus one %0d", m[k].sum(),
                 m[k].sum() with (int'(item) + 1));
        w[1] = '{default: quad_t'{4'h7, 4'h8, 4'h9, 4'ha}};
        w[2][100] = '{4'h1, 4'h2, 4'h3, 4'h4};
        $display("w %h %h %h %h %h", w[1][4095][3], w[1][0][1], w[0][0][0], w[2][100][2],
                 w[2][99][2]);
        #2 $display("after commit %0d %0d", m[6][1], m[6][16383]);
        $finish;
    end
    initial begin
        #1 m[6] <= '{default: 8'd4};
        $display("before commit %0d", m[6][1]);
    end
endmodule
