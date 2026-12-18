// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/batched_predicates.sv
// IEEE 1800-2009 16.5, 16.6, 16.13, 16.13.6, 16.15.1, 20.11: predicate assertions
// led by four clock edges, one edge leading more than sixty of them, beside
// assertions whose property calls a function on the same clock; failures of
// one time step run their actions in declaration order. Control tasks act
// after a clock tick in its time step and between ticks, on attempts in
// progress and on the attempt of the tick; a disable pulse and a disable
// held across ticks end attempts in progress. An unknown predicate is false.
`timescale 1ns / 1ns
module tb;
    logic clk = 1'b0;
    logic clk2 = 1'b0;
    logic rst = 1'b1;
    logic dis = 1'b0;
    logic [7:0] n = 8'd0;
    logic [3:0] mem [0:3] = '{4'd0, 4'd0, 4'd0, 4'd0};
    int ge_fail = 0;
    int neg_fail = 0;
    int slow_fail = 0;
    int arr_fail = 0;
    int smp_fail = 0;
    int x_fail = 0;
    logic [1:0] xs = 2'b0x;

    function automatic logic differs(logic [7:0] value, logic [7:0] other);
        return value != other;
    endfunction

    // The sampled value of n at the tick of time 10 * k + 5 is k.
    always #5 clk = ~clk;
    always #7 clk2 = ~clk2;
    always @(posedge clk) begin
        n <= n + 8'd1;
        mem[n[1:0]] <= n[3:0];
    end

    for (genvar i = 0; i < 70; i++) begin : g
        localparam logic [5:0] K = 6'(i);
        a_ge: assert property (@(posedge clk) disable iff (rst) n[5:0] == K |-> n[6] == 1'b0)
            else ge_fail++;
    end

    a_neg: assert property (@(negedge clk) disable iff (rst) n != 8'd20) else neg_fail++;
    a_slow: assert property (@(posedge clk2) disable iff (rst) $rose(n[3]) |-> n[2:0] != 3'd0)
        else slow_fail++;
    a_slow_neg: assert property (@(negedge clk2) n[1:0] != 2'd1 |=> n[0]) else slow_fail++;
    a_arr: assert property (@(posedge clk) disable iff (rst) n >= 8'd4 |-> mem[n[1:0]] == 4'(n - 8'd4))
        else arr_fail++;
    a_smp: assert property (@(posedge clk) disable iff (rst)
                            $rose(n[1]) |-> $past(n[1]) == 1'b0 && ($stable(n[7]) || $changed(n[7])))
        else smp_fail++;

    // An unknown predicate is false (16.6): the first fails at every tick,
    // the second succeeds vacuously.
    a_x: assert property (@(posedge clk) disable iff (rst) xs != 2'b01) else x_fail++;
    a_x_ante: assert property (@(posedge clk) disable iff (rst) xs[0] |-> 1'b0) else x_fail++;

    o1: assert property (@(posedge clk) disable iff (rst) n != 8'd46) else $display("%0t o1", $time);
    o2: assert property (@(posedge clk) disable iff (rst) differs(n, 8'd46))
        else $display("%0t o2", $time);
    o3: assert property (@(posedge clk) disable iff (rst) !n[0] |-> n != 8'd46)
        else $display("%0t o3", $time);
    o4: assert property (@(posedge clk) disable iff (rst) differs(n, 8'd46) || n[7])
        else $display("%0t o4", $time);
    o5: assert property (@(posedge clk) disable iff (rst) n[7:4] != 4'd2 || n[3:0] != 4'd14)
        else $display("%0t o5", $time);

    c_off: assert property (@(posedge clk) disable iff (rst) n[1:0] != 2'd3)
        else $display("%0t c_off", $time);
    c_kill: assert property (@(posedge clk) disable iff (rst) n[1:0] == 2'd2 |=> n[1:0] != 2'd3)
        else $display("%0t c_kill", $time);
    c_pending: assert property (@(posedge clk) disable iff (rst) n[1:0] == 2'd2 |=> n[1:0] != 2'd3)
        else $display("%0t c_pending", $time);
    c_dis: assert property (@(posedge clk) disable iff (dis) n[1:0] == 2'd0 |=> n[1:0] != 2'd1)
        else $display("%0t c_dis", $time);

    initial begin
        // Ends c_dis's attempt of 205; disables the ticks of 255 and 265
        // and ends the attempt of 245.
        #209 dis = 1'b1;
        #2 dis = 1'b0;
        #37 dis = 1'b1;
        #20 dis = 1'b0;
    end

    initial begin
        #12 rst = 1'b0;
        // After the tick of 195, before the Observed region: c_off checks
        // nothing at 195, the kill ends c_kill's attempt of 185, and
        // c_pending's attempt of 185 still fails at 195.
        repeat (19) @(posedge clk);
        $assertoff(0, tb.c_off, tb.c_pending);
        $assertkill(0, tb.c_kill);
        #3 $asserton(0, tb.c_off, tb.c_kill, tb.c_pending);
        // Between ticks: the kill ends c_kill's attempt of 265.
        #70 $assertkill(0, tb.c_kill);
        $asserton(0, tb.c_kill);
        #62 $assertoff(0, tb.c_off, tb.c_kill, tb.c_pending, tb.c_dis);
        #438 $display("ge %0d neg %0d slow %0d arr %0d smp %0d x %0d", ge_fail, neg_fail,
                      slow_fail, arr_fail, smp_fail, x_fail);
        $finish(2);
    end
endmodule
