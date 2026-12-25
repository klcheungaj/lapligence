// llg-test-fixture: simb-net-cells driven cells of a whole net-array inout
// IEEE 1800-2009 23.3.3.7: each cell of the 4,500-cell inout is one network
// with two drivers, a loop-generate assignment in the child and the parent's
// whole-array assignment; generated code must stay a table row per cell.
`timescale 1ns/1ns
module child(inout wire [7:0] c [0:4499], input logic en);
    logic [7:0] v [0:4499];
    integer i;
    initial for (i = 0; i < 4500; i++) v[i] = 8'(i * 5);
    genvar g;
    for (g = 0; g < 4500; g++) begin : d
        assign c[g] = en ? v[g] : 8'hzz;
    end
endmodule
module tb;
    wire [7:0] n [0:4499];
    logic [7:0] p [0:4499];
    logic en;
    integer i, s;
    child u(.c(n), .en(en));
    assign n = p;
    initial begin
        en = 1'b0;
        for (i = 0; i < 4500; i++) p[i] = 8'hzz;
        p[7] = 8'h3c;
        #1 $display("%h %h %h %v", n[0], n[7], u.c[7], n[0][0]);
        en = 1'b1;
        #1 s = 0;
        for (i = 0; i < 4500; i++) if (i != 7) s = s + n[i];
        $display("%0d %b %h %v", s, n[7], u.c[4499], n[1][0]);
        p[7] = 8'hzz;
        #1 $display("%h %h", n[7], u.c[7]);
        $finish(0);
    end
endmodule
