// llg-test-fixture: tests/fixtures/sim/time_step/rare_work.sv
// Work that only some time steps hold, coming and going between steps:
// delayed nonblocking updates that mature at a clock edge beside the edge's
// own updates of the same variable, or alone between edges; a net with an
// inertial delay, one of whose pulses is shorter than the delay; a tran pair
// whose driver is enabled at some steps only; and a clocking block. A
// clocked register updates at every edge meanwhile. One printer waits on all
// of them, so every line's position follows from the region order of
// IEEE 1800-2009 4.5.
`timescale 1ns / 1ns
module tb;
    logic clk = 1'b0;
    always #5 clk = ~clk;

    int unsigned cyc = 0;
    logic [7:0] r = 8'd0;
    always @(posedge clk) begin
        cyc <= cyc + 1;
        r <= r + 8'd3;
    end

    // dl: an update issued at an edge with cyc % 3 == 0 matures at the next
    // edge, where the update issued there commits after it.
    logic [7:0] dl = 8'd0;
    always @(posedge clk) begin
        if (cyc % 3 == 0) dl <= #10 8'(cyc + 100);
        if (cyc % 3 == 1) dl <= 8'(cyc);
    end

    // late: matures 3 ns after the edge, in a step of its own.
    logic [7:0] late = 8'd0;
    always @(posedge clk) if (cyc % 2 == 0) late <= #3 8'(cyc + 50);

    logic src = 1'b0;
    wire #3 dly = src;

    logic en = 1'b0, v = 1'b0;
    wire n1, n2;
    assign n1 = en ? v : 1'bz;
    tran t0(n1, n2);

    clocking cb @(posedge clk);
        input r;
    endclocking

    initial begin
        #1;
        forever begin
            @(r, dl, late, dly, n2);
            $display("%0t r=%0d dl=%0d late=%0d dly=%b n2=%b", $time, r, dl, late, dly, n2);
        end
    end

    always @(posedge clk) $strobe("%0t strobe cyc=%0d r=%0d dl=%0d cb.r=%0d", $time, cyc, r, dl, cb.r);

    initial begin
        #9 en = 1'b1;
        v = 1'b1;
        #3 src = 1'b1;  // 12
        #1 src = 1'b0;  // 13: shorter than the delay, no change of dly
        #6 v = 1'b0;    // 19
        #2 en = 1'b0;   // 21
        #1 src = 1'b1;  // 22
        #9 src = 1'b0;  // 31
        #8 en = 1'b1;   // 39
        #23;            // 62
        $display("%0t end cyc=%0d r=%0d dl=%0d late=%0d dly=%b n2=%b", $time, cyc, r, dl, late,
                 dly, n2);
        $finish;
    end
endmodule
