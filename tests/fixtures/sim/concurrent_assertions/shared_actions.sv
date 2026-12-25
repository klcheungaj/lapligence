// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/shared_actions.sv
// IEEE 1800-2009 16.14.1, 16.15.6, 27.4: the pass and fail actions of the
// assertions of several generate blocks, which differ only in the block's
// own values, each report their own block: plain, suspended by a delay,
// property and procedural assertions.
`timescale 1ns / 1ns
module tb;
    localparam int N = 6;
    logic clk = 1'b0;
    int step = -1;
    int passes[N];
    always #5 clk = ~clk;
    for (genvar i = 0; i < N; i++) begin : g
        localparam int K = 10 * i + 3;
        logic [7:0] mine = 8'(i * 7);
        wire hit = step == i;
        a: assert property (@(posedge clk) !hit) passes[i]++;
            else $display("%0t a %0d K=%0d mine=%0d", $time, i, K, mine);
        d: assert property (@(posedge clk) step != i + 100)
            else begin
                #2 $display("%0t d %0d K=%0d", $time, i, K);
            end
        p: assert property (@(posedge clk) not (hit ##1 hit))
            else $display("%0t p %0d", $time, i);
        always @(posedge clk)
            if (step == i + 200)
                q: assert property (step != i + 200) else $display("%0t q %0d mine=%0d", $time, i, mine);
    end
    task automatic hold(int value, int cycles);
        @(negedge clk) step = value;
        for (int cycle = 0; cycle < cycles; cycle++) @(negedge clk);
        step = -1;
        @(negedge clk);
    endtask
    initial begin
        hold(2, 1);
        hold(4, 2);
        hold(103, 1);
        hold(205, 1);
        hold(0, 1);
        #20;
        for (int i = 0; i < N; i++) $display("passes %0d %0d", i, passes[i]);
        $finish;
    end
endmodule
