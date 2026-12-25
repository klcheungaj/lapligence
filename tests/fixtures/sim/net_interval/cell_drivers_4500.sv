// llg-test-fixture: simb-net-cells one continuous driver per net-array cell
// IEEE 1800-2009 27.4: each loop generate iteration owns its assignment, so
// every cell of the 4,500-cell array is driven; generated code must not grow
// by a process body per cell. Cell 10 has a second driver (6.6.1 resolution).
`timescale 1ns/1ns
module tb;
    wire [7:0] n [0:4499];
    logic [7:0] src [0:4499];
    logic en;
    integer i, s;
    genvar g;
    for (g = 0; g < 4500; g++) begin : d
        assign n[g] = src[g] ^ 8'(g);
    end
    assign n[10] = en ? 8'h0f : 8'hzz;
    initial begin
        en = 1'b0;
        for (i = 0; i < 4500; i++) src[i] = 8'(i * 7);
        #1 s = 0;
        for (i = 0; i < 4500; i++) s = s + n[i];
        i = 2345;
        $display("%0d %h %h %h %h", s, n[0], n[4499], n[i], n[10]);
        src[3] = 8'hff;
        #1 $display("%h %h", n[3], n[4]);
        en = 1'b1;
        #1 $display("%b", n[10]);
        $finish(0);
    end
endmodule
