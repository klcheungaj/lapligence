// A right-to-left stream with a slice between two signed descriptor arrays
// (defect found on the way): the reordered default and the reordered written
// cells keep the signed cell type of the target.
`timescale 1ns / 1ns
module tb;
    int words [8192];
    int rw [8192];
    initial begin
        words = '{default: int'(32'h000000ff)};
        words[3] = int'(32'h00000080);
        rw = {<< 8 {words}};
        $display("%0d %0d %0d %0d", rw[0], rw[8188], rw[8191], rw[100] / 2);
        $finish;
    end
endmodule
