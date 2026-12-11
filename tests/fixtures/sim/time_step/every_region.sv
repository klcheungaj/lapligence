// llg-test-fixture: tests/fixtures/sim/time_step/every_region.sv
// Work queued in one region at a time, each region with a single printer, so
// every line's position follows from the region order of IEEE 1800-2009 4.5:
// Active, Inactive (#0), NBA, Active again, Observed (concurrent assertion),
// Reactive (program), Re-NBA back to Active, Postponed ($strobe). At time 0 a
// tran pair and a net with two drivers settle before the first print.
`timescale 1ns / 1ns
program prg(input logic clk, input int cyc, input logic [15:0] r0, output logic [15:0] q);
    initial forever begin
        @(posedge clk);
        if (cyc < 3) $display("%0t R cyc=%0d r0=%0d", $time, cyc, r0);
        q <= r0 + 16'd100;
    end
endprogram

module tb;
    localparam int CYCLES = 2000;
    logic clk = 1'b0;
    always #5 clk = ~clk;

    int cyc = 0;
    always @(posedge clk) cyc <= cyc + 1;

    logic [15:0] r [16];
    for (genvar i = 0; i < 16; i++) begin : g
        logic [15:0] v = 16'(i);
        always @(posedge clk) v <= v + 16'(i) + 16'd1;
        assign r[i] = v;
    end

    logic [15:0] q;
    prg p(.clk(clk), .cyc(cyc), .r0(r[0]), .q(q));

    always @(posedge clk) if (cyc < 3) $display("%0t A cyc=%0d r0=%0d r15=%0d", $time, cyc, r[0], r[15]);
    initial forever begin
        @(posedge clk);
        #0 if (cyc < 3) $display("%0t I cyc=%0d r15=%0d", $time, cyc, r[15]);
    end
    always @(r[15]) if ($time > 0 && cyc < 4) $display("%0t N r15=%0d", $time, r[15]);
    always @(q) if (cyc < 4) $display("%0t Q q=%0d", $time, q);
    always @(posedge clk) if (cyc < 3) $strobe("%0t S cyc=%0d r0=%0d q=%0d", $time, cyc, r[0], q);

    int passes = 0;
    assert property (@(posedge clk) cyc >= 0) passes++;

    wire a, b;
    assign a = 1'b1;
    tran t0(a, b);
    logic x = 1'b0, y = 1'b1;
    wire w;
    assign w = x;
    assign w = y;
    initial #1 $display("%0t tran b=%b wired w=%b", $time, b, w);

    logic [15:0] sum;
    always_comb begin
        sum = 16'd0;
        for (int k = 0; k < 16; k++) sum = sum ^ (r[k] + 16'(k));
    end

    initial begin
        #(10 * CYCLES + 1);
        $display("%0t end cyc=%0d sum=%h r15=%0d passes=%0d", $time, cyc, sum, r[15], passes);
        $finish;
    end
endmodule
