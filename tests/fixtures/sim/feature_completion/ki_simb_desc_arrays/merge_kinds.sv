// An ambiguous condition selects between two whole fixed arrays of strings,
// of 6 and of 5000 elements (stored on use): the result keeps every element
// both operands share and takes the empty string where they differ.
`timescale 1ns / 1ns
module tb;
    string a [6];
    string b [6];
    string c [6];
    string la [5000];
    string lb [5000];
    string lc [5000];
    logic sel;
    initial begin
        a[1] = "same";
        b[1] = "same";
        a[2] = "left";
        b[3] = "right";
        sel = 1'bx;
        c = sel ? a : b;
        $display("c %s|%s|%s|%s|%s|", c[0], c[1], c[2], c[3], c[5]);
        la[10] = "same";
        lb[10] = "same";
        la[4000] = "left";
        lb[4999] = "right";
        lc[20] = "old";
        lc = sel ? la : lb;
        $display("lc %s|%s|%s|%s|%s|", lc[10], lc[20], lc[4000], lc[4999], lc[0]);
        $finish;
    end
endmodule
