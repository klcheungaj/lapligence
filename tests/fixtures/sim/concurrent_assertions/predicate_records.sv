// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/predicate_records.sv
// IEEE 1800-2009 16.13.6, 16.13, 20.11: more predicate assertions than one
// block of records holds, with `|=>` attempts alive across a clock, beside a
// sequence and a property assertion on the same clock; a disable pulse and
// $assertkill end pending attempts, which later attempts reuse.
`timescale 1ns / 1ns
module tb;
    logic clk = 1'b0;
    logic rst = 1'b1;
    logic [7:0] n = 8'd0;
    int next_fail = 0;
    int now_fail = 0;
    int plain_pass = 0;
    int seq_fail = 0;
    int prop_fail = 0;

    always #5 clk = ~clk;
    always @(posedge clk) n <= n + 8'd1;

    a_seq: assert property (@(posedge clk) disable iff (rst) n[1:0] == 2'd3 |=> ##1 n[1:0] == 2'd1)
        else seq_fail++;

    for (genvar i = 0; i < 1100; i++) begin : g
        localparam logic [7:0] K = 8'(i);
        localparam logic [1:0] M = 2'(i % 3);
        a_next: assert property (@(posedge clk) disable iff (rst) n[4:0] == K[4:0] |=> n[1:0] != M)
            else next_fail++;
        a_now: assert property (@(posedge clk) disable iff (rst) n[5:0] == K[5:0] |-> n[6] == K[6])
            else now_fail++;
    end

    a_prop: assert property (@(posedge clk) disable iff (rst) if (n[0]) n[2:0] != 3'd5)
        else prop_fail++;
    a_plain: assert property (@(posedge clk) n < 8'd200) plain_pass++;
    a_shown: assert property (@(posedge clk) disable iff (rst) n[2:0] == 3'd6 |=> n[2:0] == 3'd0)
        else $display("%0t a_shown fails", $time);

    initial begin
        #12 rst = 1'b0;
        #130 $assertkill(0, tb.g[77].a_next);
        #10 $asserton(0, tb.g[77].a_next);
        #49 rst = 1'b1;
        #8 rst = 1'b0;
        #191;
        $display("next %0d now %0d plain %0d seq %0d prop %0d", next_fail, now_fail, plain_pass,
                 seq_fail, prop_fail);
        $finish;
    end
endmodule
