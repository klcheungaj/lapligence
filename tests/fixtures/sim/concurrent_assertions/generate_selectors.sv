// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/generate_selectors.sv
// IEEE 1800-2009 20.11, 27.4: assertion control tasks name concurrent and
// immediate assertions inside loop generate instances (`g[1]`) and a named
// conditional generate block.
`timescale 1ns / 1ns
module tb;
    logic clk = 1'b0;
    logic [7:0] n = 8'd0;
    int top_fail = 0, gen_fail = 0, sub_fail = 0, imm_fail = 0;

    always #5 clk = ~clk;
    always @(posedge clk) n <= n + 8'd1;

    a_top: assert property (@(posedge clk) n == 8'd3 |=> n == 8'd9) else top_fail++;
    for (genvar i = 0; i < 2; i++) begin : g
        a_gen: assert property (@(posedge clk) n == 8'd3 |=> n == 8'd9) else gen_fail++;
        always @(negedge clk) a_imm: assert (n != 8'd5) else imm_fail++;
    end
    if (1) begin : s
        a_sub: assert property (@(posedge clk) n == 8'd3 |=> n == 8'd9) else sub_fail++;
    end

    initial begin
        #37 $assertkill(0, tb.a_top);
        $assertkill(0, tb.g[1].a_gen);
        $assertkill(0, tb.s.a_sub);
        $assertoff(0, tb.g[0].a_imm);
        #2 $asserton(0, tb.a_top, tb.g[1].a_gen, tb.s.a_sub);
        #30 $display("top %0d gen %0d sub %0d imm %0d", top_fail, gen_fail, sub_fail, imm_fail);
        $finish;
    end
endmodule
