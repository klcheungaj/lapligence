`timescale 1ns / 1ns
// A harness process asks a helper instance to build its expected data at a
// later time step: an automatic function whose nested loops take about
// 12.8 million iterations, all in one time step, as a testbench model does
// (IEEE 1800-2009 12.7.1: a loop runs until its condition is false). A
// second harness does the same in the same time step; each finishes its
// computation and the run goes on.
module tables;
    int total;

    // The base-3 digit k of b, by repeated division.
    function automatic int digit(input int b, input int k);
        int v = b;
        for (int i = 0; i < k; i++) begin
            v = v / 3;
        end
        return v % 3;
    endfunction

    // 16 loop iterations per item: one outer, five digit positions and the
    // divisions 0 + 1 + 2 + 3 + 4.
    function automatic bit build(input int n);
        longint s = 0;
        for (int i = 0; i < n; i++) begin
            for (int t = 0; t < 5; t++) begin
                s += longint'(digit(i % 243, t));
            end
        end
        total = int'(s);
        return 1'b1;
    endfunction
endmodule

module harness #(parameter int N = 1) (input logic clk);
    tables u_t ();
    bit done = 1'b0;
    bit ok = 1'b0;
    initial begin
        #2;
        @(posedge clk);
        ok = u_t.build(N);
        done = 1'b1;
    end
endmodule

module tb;
    logic clk = 1'b0;
    always #1 clk = ~clk;
    harness #(.N(800000)) u_h0 (.clk(clk));
    harness #(.N(700001)) u_h1 (.clk(clk));
    initial begin
        wait (u_h0.done && u_h1.done);
        $display("%0t u_h0 ok=%0d total=%0d", $time, u_h0.ok, u_h0.u_t.total);
        $display("%0t u_h1 ok=%0d total=%0d", $time, u_h1.ok, u_h1.u_t.total);
        #1 $display("%0t done", $time);
        $finish;
    end
endmodule
