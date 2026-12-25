// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/settled_predicates.sv
// IEEE 1800-2009 16.5, 16.9.3, 16.12, 16.13, 20.11: predicate assertions whose
// sampled inputs, histories, array cells and disable conditions hold for many
// clock ticks and then change: in a Preponed sample, an NBA register, a
// $past window, a value change function, a wide vector, an indexed cell, a
// gated or differently clocked $past, x and z values, a change that returns
// in its own time step, a disable condition and the control tasks. Every
// result is reported where its sampled values say, and one of twenty
// generate-block assertions fails alone.
`timescale 1ns / 1ns
module tb;
    logic clk = 1'b0;
    logic clk2 = 1'b0;
    logic rst = 1'b1;
    logic a = 1'b0, b = 1'b0, c = 1'b0, d = 1'b0, e = 1'b0, f = 1'b0, g = 1'b0, h = 1'b0, k = 1'b0;
    logic en = 1'b0, en2 = 1'b0, never = 1'b0;
    logic xin = 1'bx;
    logic [127:0] w = '0;
    logic [3:0] mem [0:7] = '{default: 4'h0};
    logic [2:0] idx = 3'd0;
    logic [7:0] q = 8'd0;
    logic [19:0] bus = '0;

    always #5 clk = ~clk;
    always #3 clk2 = ~clk2;
    always @(posedge clk) q <= q + {7'd0, c};

    a_vac: assert property (@(posedge clk) disable iff (rst) a |-> b)
        else $display("%0t a_vac", $time);
    a_not: assert property (@(posedge clk) a |-> !b)
        else $display("%0t a_not", $time);
    a_past2: assert property (@(posedge clk) $past(a, 2) |-> b)
        else $display("%0t a_past2", $time);
    a_pastc: assert property (@(posedge clk) $past(c, 2) |-> never)
        else $display("%0t a_pastc", $time);
    a_rose: assert property (@(posedge clk) $rose(c) |-> never)
        else $display("%0t a_rose", $time);
    a_fell: assert property (@(posedge clk) $fell(c) |-> never)
        else $display("%0t a_fell", $time);
    a_q: assert property (@(posedge clk) q == 8'd2 |-> never)
        else $display("%0t a_q", $time);
    a_stable: assert property (@(posedge clk) disable iff (rst) $stable(w))
        else $display("%0t a_stable", $time);
    a_wide: assert property (@(posedge clk) w[100] |-> b)
        else $display("%0t a_wide", $time);
    a_mem: assert property (@(posedge clk) mem[idx] != 4'hf)
        else $display("%0t a_mem", $time);
    a_dis: assert property (@(posedge clk) disable iff (en) d |-> never)
        else $display("%0t a_dis", $time);
    a_ctl: assert property (@(posedge clk) e |-> never)
        else $display("%0t a_ctl", $time);
    a_glitch: assert property (@(posedge clk) g |-> never)
        else $display("%0t a_glitch", $time);
    a_x: assert property (@(posedge clk) xin |-> never)
        else $display("%0t a_x", $time);
    a_next: assert property (@(posedge clk) f |=> never)
        else $display("%0t a_next", $time);
    a_gate: assert property (@(posedge clk) $past(h, 1, en2) |-> never)
        else $display("%0t a_gate", $time);
    a_clk2: assert property (@(posedge clk) $past(k, 1, 1'b1, @(posedge clk2)) |-> never)
        else $display("%0t a_clk2", $time);

    for (genvar i = 0; i < 20; i++) begin : gen
        a_bus: assert property (@(posedge clk) disable iff (rst) bus[i] |-> never)
            else $display("%0t gen %0d", $time, i);
    end

    initial begin
        #20 rst = 1'b0;
        #80 a = 1'b1;
        #20 b = 1'b1;
        #20 a = 1'b0;
        #10 b = 1'b0;
        #50 c = 1'b1;
        #30 c = 1'b0;
        #70 w = 128'd1 << 100;
        #20 w = '0;
        #80 mem[3] = 4'hf;
        #20 idx = 3'd3;
        #20 mem[3] = 4'h0;
        #10 idx = 3'd0;
        #10 mem[0] = 4'hf;
        #10 mem[0] = 4'h0;
        #30 en = 1'b1;
        #10 d = 1'b1;
        #30 en = 1'b0;
        #20 d = 1'b0;
        #20 en = 1'b1;
        #10 d = 1'b1;
        #10 en = 1'b0;
        #10 d = 1'b0;
        #10 e = 1'b1;
        #10 $assertoff(0, tb.a_ctl);
        #20 $asserton(0, tb.a_ctl);
        #10 e = 1'b0;
        #40 g = 1'b1;
        g = 1'b0;
        #20 xin = 1'b1;
        #10 xin = 1'bz;
        #10 xin = 1'b0;
        #20 f = 1'b1;
        #10 f = 1'b0;
        #30 h = 1'b1;
        #10 en2 = 1'b1;
        #10 en2 = 1'b0;
        #10 h = 1'b0;
        #10 en2 = 1'b1;
        #20 en2 = 1'b0;
        #10 k = 1'b1;
        #10 k = 1'b0;
        #10 bus = 20'd1 << 7;
        #10 bus = '0;
        #30 $finish(2);
    end
endmodule
