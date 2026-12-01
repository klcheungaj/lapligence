// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/clock_fanout.sv
// Each assertion and each sampled-value clock ticks on its own clock only,
// with two clocks that never tick together, a signal that changes every time
// unit and clocks nothing, and multiclock sequences declared before and after
// the single-clock assertions of their second clock (IEEE 1800-2009 16.5.1,
// 16.9.3, 16.13, 16.14.1). Results are counted, so they do not depend on the
// order of action blocks within a time step.
`timescale 1ns / 1ns
module tb;
    logic clka = 1'b0;
    logic clkb = 1'b0;
    logic noise = 1'b0;
    logic rst = 1'b1;
    logic [3:0] n = 4'd0;
    int pa = 0, fa = 0, pb = 0, fb = 0, pm = 0, fm = 0, pm2 = 0, fm2 = 0;
    int pd = 0, pr = 0, fr = 0, ps = 0, fs = 0;

    always #5 clka = ~clka;   // posedges at 5, 15, ..., 195: tick k samples n == k
    always #8 clkb = ~clkb;   // posedges at 8, 24, ..., 184
    always #1 noise = ~noise; // 1 in the Preponed region of every even time
    always @(posedge clka) n <= n + 4'd1;

    // clka then clkb: declared before the assertions clocked by clkb.
    a_m: assert property (@(posedge clka) (n[1:0] == 2'd3) ##1 @(posedge clkb) 1'b1)
        pm++; else fm++;
    a_a: assert property (@(posedge clka) n[0] == 1'b0) pa++; else fa++;
    a_b: assert property (@(posedge clkb) 1'b1) pb++; else fb++;
    a_d: assert property (@(posedge clka) disable iff (rst) 1'b1) pd++;
    a_r: assert property (@(posedge clka) $past(n) == n - 4'd1) pr++; else fr++;
    a_s: assert property (@(posedge clkb) $stable(noise)) ps++; else fs++;
    // clkb then clka: declared after the assertions clocked by clka.
    a_m2: assert property (@(posedge clkb) 1'b1 ##1 @(posedge clka) 1'b1)
        pm2++; else fm2++;

    initial begin
        #12 rst = 1'b0;
        #187;
        $display("a %0d %0d b %0d %0d m %0d %0d m2 %0d %0d d %0d r %0d %0d s %0d %0d",
                 pa, fa, pb, fb, pm, fm, pm2, fm2, pd, pr, fr, ps, fs);
        $finish(0);
    end
endmodule
