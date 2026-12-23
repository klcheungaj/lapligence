// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/registration_tables.sv
// IEEE 1800-2009 16.13, 16.15.1, 16.15.3, 20.11, 27.4: more concurrent
// assertions and sampled signals than one registration table holds; each
// block's assertion reports its own index, so a row registered with another
// block's clock, signal, form, action or name shows in the output.
`timescale 1ns / 1ns
module tb;
    localparam int N = 1100;
    logic clk = 1'b0;
    logic rst = 1'b0;
    int step = -1;
    always #5 clk = ~clk;
    for (genvar i = 0; i < N; i++) begin : g
        wire hit = step == i;
        if (i % 4 == 0) begin : k
            a: assert property (@(posedge clk) !$rose(hit))
                else $display("%0t a %0d", $time, i);
        end else if (i % 4 == 1) begin : k
            c: cover property (@(posedge clk) hit) $display("%0t c %0d", $time, i);
        end else if (i % 4 == 2) begin : k
            s: assert property (@(posedge clk) hit |-> ##1 hit)
                else $display("%0t s %0d", $time, i);
        end else begin : k
            d: assert property (@(posedge clk) disable iff (rst) !hit)
                else $display("%0t d %0d", $time, i);
        end
    end
    // Each hit lasts one clock cycle and the next one starts two cycles
    // later, so no two reports share a time step.
    task automatic hit_at(int i);
        @(negedge clk) step = i;
        @(negedge clk) step = -1;
        @(negedge clk);
    endtask
    initial begin
        hit_at(0);
        hit_at(1);
        hit_at(2);
        hit_at(3);
        hit_at(1023);
        hit_at(1024);
        hit_at(1025);
        hit_at(1026);
        hit_at(1099);
        rst = 1'b1;
        hit_at(1099);
        rst = 1'b0;
        $assertoff(0, g[1024].k.a);
        hit_at(1024);
        $asserton(0, g[1024].k.a);
        hit_at(1024);
        $assertoff(0, g[1025].k.c);
        hit_at(1025);
        $asserton(0, g[1025].k.c);
        hit_at(1025);
        $display("%0t done", $time);
        $finish;
    end
endmodule
