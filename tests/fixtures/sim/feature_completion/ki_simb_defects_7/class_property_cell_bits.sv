// Bit and part selects of one element of a multidimensional class property,
// with constant and run-time indices, read and written (IEEE 1800-2009
// 7.4.5, 7.4.6, 8.5). Formerly a located SIM-011 limit.
class grid_c;
    int g[2][3];
endclass
module tb;
    grid_c o;
    int i, j;
    initial begin
        o = new;
        o.g[1][2][3] = 1'b1;
        i = 1;
        j = 2;
        o.g[i][j][7:5] = 3'b101;
        o.g[0][j][i] = 1'b1;
        $display("%0d %0d %b %b", o.g[1][2], o.g[0][2], o.g[i][j][3], o.g[1][2][7:4]);
        $finish;
    end
endmodule
