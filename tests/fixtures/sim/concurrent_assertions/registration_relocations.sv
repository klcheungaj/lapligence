// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/registration_relocations.sv
// IEEE 1800-2009 16.9.3, 16.15.1, 16.15.3, 27.4: N loop generate blocks, each
// with an assert or a cover without an action block over a sampled value of
// its own signal; the asserts never fail. Registration rows hold no
// address, so the model's load-time relocations do not grow with N.
`timescale 1ns / 1ns
`ifndef N
`define N 1100
`endif
module tb;
    localparam int N = `N;
    logic clk = 1'b0;
    logic rst = 1'b1;
    logic [11:0] count = 12'd0;
    always #5 clk = ~clk;
    always @(posedge clk) count <= count + 12'd1;
    for (genvar i = 0; i < N; i++) begin : g
        localparam logic [11:0] K = 12'(i);
        wire hit = count == K;
        if (i % 2 == 0) begin : k
            a: assert property (@(posedge clk) disable iff (rst) !($rose(hit) && $fell(hit)));
        end else begin : k
            c: cover property (@(posedge clk) $rose(hit));
        end
    end
    initial begin
        #20 rst = 1'b0;
        #100 $display("%0t done", $time);
        $finish;
    end
endmodule
