// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/followed_domains.sv
// IEEE 1800-2009 16.9.3: sampled value functions in procedural code whose
// arguments hold for many clock ticks and then change: a 1-bit signal at
// several depths, an expression of two signals, a 100-bit vector and a part
// of it three ticks back, an indexed array cell and its index, a value change
// function of an NBA register, a gated $past and one of another clock, x and
// z values and a change that returns within its own time step. Every tick
// prints what the samples hold.
`timescale 1ns / 1ns
module tb;
    logic clk = 1'b0;
    logic clk2 = 1'b0;
    logic a = 1'b0, b = 1'b0, c = 1'b0, en = 1'b0, k = 1'b0;
    logic [99:0] w = '0;
    logic [3:0] mem [0:7] = '{default: 4'h0};
    logic [2:0] idx = 3'd0;
    logic [7:0] q = 8'd0;

    always #5 clk = ~clk;
    always #3 clk2 = ~clk2;
    always @(posedge clk) q <= q + {7'd0, c};

    always @(posedge clk)
        $display("%0t p %b%b%b %b %h %h %h %b%b%b%b %b %b %h", $time, $past(a), $past(a, 2), $past(a, 4),
                 $past(a & b), $past(w), $past(w[63:60] ^ w[99:96], 3), $past(mem[idx]),
                 $rose(c), $fell(c), $stable(w), $changed(q), $past(c, 1, en),
                 $past(k, 1, 1'b1, @(posedge clk2)), $past(q, 2));

    initial begin
        #20 a = 1'b1;
        #20 b = 1'b1;
        #20 a = 1'b0;
        #10 b = 1'b0;
        #30 c = 1'b1;
        #30 c = 1'b0;
        #20 w = 100'd1 << 97;
        #20 w = '0;
        #20 w[62] = 1'bx;
        #10 w[62] = 1'bz;
        #10 w = '0;
        #20 mem[3] = 4'hf;
        #20 idx = 3'd3;
        #20 mem[3] = 4'h5;
        #10 idx = 3'd0;
        #10 mem[0] = 4'h9;
        #10 mem[0] = 4'h0;
        #12 en = 1'b1;
        #6 c = 1'b1;
        #10 en = 1'b0;
        #20 c = 1'b0;
        #10 en = 1'b1;
        #14 en = 1'b0;
        #13 k = 1'b1;
        #10 k = 1'b0;
        #5 a = 1'b1;
        a = 1'b0;
        #20 a = 1'bx;
        #10 a = 1'bz;
        #10 a = 1'b0;
        #40 $finish(2);
    end
endmodule
