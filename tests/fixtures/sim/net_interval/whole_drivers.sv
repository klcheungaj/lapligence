// llg-test-fixture: simb-net-cells whole-array continuous drivers of net arrays
// IEEE 1800-2009 10.3 / 7.6: `assign n = src` drives each cell of `n` from the
// cell of `src` at the same position; generated code must not grow with the
// cell count. `src` (6,000 cells) is stored sparse, `ds` dense; a member reads
// cells of both, an event control waits on one, and a force splits one run.
`timescale 1ns/1ns
module tb;
    wire [7:0] n [0:5999];
    wire signed [11:0] d [0:999];
    logic [7:0] src [0:5999];
    logic signed [11:0] ds [0:999];
    wire [8:0] m;
    integer i, s, t, hits;
    assign n = src;
    assign d = ds;
    assign m = n[5] + d[7];
    initial hits = 0;
    always @(n[4000]) if ($time > 0) hits = hits + 1;
    initial begin
        for (i = 0; i < 6000; i++) src[i] = 8'(i * 3);
        for (i = 0; i < 1000; i++) ds[i] = 12'(i * 5 - 2000);
        #1 s = 0;
        t = 0;
        for (i = 0; i < 6000; i++) s = s + n[i];
        for (i = 0; i < 1000; i++) t = t + d[i];
        $display("%0d %0d %0d %h %0d", s, t, m, n[4000], d[7]);
        src[4000] = 8'hff;
        ds[7] = -12'sd1;
        #1 $display("%h %0d %0d %0d", n[4000], d[7], m, hits);
        force n[3] = 8'h55;
        #1 $display("%h %h %h", n[3], n[2], n[4]);
        release n[3];
        #1 $display("%h", n[3]);
        $finish(0);
    end
endmodule
