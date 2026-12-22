// $asserton after a clock tick, in the same time step and before the
// Observed region, lets that tick begin an attempt; one after the Observed
// region (a program's Reactive code) or in a later step does not
// (IEEE 1800-2009 4.4.2.5, 20.12).
`timescale 1ns / 1ns
module tb;
    logic clk = 1'b0;
    logic [7:0] n = 8'd0;
    always #5 clk = ~clk;
    always @(posedge clk) n <= n + 8'd1;
    // Sampled n at the tick of 10 * k + 5 is k.
    a_seq: assert property (@(posedge clk) n == 8'd2 |-> ##1 n != 8'd3) else $display("%0t a_seq", $time);
    a_rep: assert property (@(posedge clk) n == 8'd2 |=> (n != 8'd5) [*3]) else $display("%0t a_rep", $time);
    a_late: assert property (@(posedge clk) n != 8'd3) else $display("%0t a_late", $time);
    a_offon: assert property (@(posedge clk) n != 8'd4) else $display("%0t a_offon", $time);
    a_neg: assert property (@(negedge clk) n != 8'd4) else $display("%0t a_neg", $time);
    a_prog: assert property (@(posedge clk) n != 8'd5) else $display("%0t a_prog", $time);
    a_kill: assert property (@(posedge clk) n == 8'd6 |=> n != 8'd7) else $display("%0t a_kill", $time);
    a_pass: assert property (@(posedge clk) n == 8'd3) $display("%0t a_pass", $time); else ;
    initial begin
        $assertoff(0, tb.a_seq, tb.a_rep, tb.a_late, tb.a_neg, tb.a_prog, tb.a_pass);
        repeat (3) @(posedge clk);
        // the tick of 25 (k = 2)
        $asserton(0, tb.a_seq, tb.a_rep);
        @(posedge clk);
        // the tick of 35 (k = 3)
        $asserton(0, tb.a_pass);
        #1 $asserton(0, tb.a_late);
        @(negedge clk);
        // the negedge of 40 (sampled n = 4)
        $asserton(0, tb.a_neg);
        @(posedge clk);
        // the tick of 45 (k = 4): off then on, one attempt
        $assertoff(0, tb.a_offon);
        $asserton(0, tb.a_offon);
        repeat (2) @(posedge clk);
        // the tick of 65 (k = 6): the attempt of a_kill begun here survives
        $assertkill(0, tb.a_kill);
        $asserton(0, tb.a_kill);
        #40 $display("done");
        $finish;
    end
    prog p(clk);
endmodule
program prog(input logic clk);
    initial begin
        repeat (6) @(posedge clk);
        // the tick of 55 (k = 5) in the Reactive region, after Observed
        $asserton(0, tb.a_prog);
        #200;
    end
endprogram
