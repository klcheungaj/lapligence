// asserton_gated_clock.sv with each $asserton replaced by the
// vpi_control(vpiAssertionEnable) calls of asserton_vpi.c (IEEE 1800-2009
// 39.5.2), which enable the same assertions at the same moments.
`timescale 1ns / 1ns
module tb;
    logic clk = 1'b0;
    logic en = 1'b1;
    logic g2 = 1'b0;
    logic [7:0] n = 8'd0;
    always #5 clk = ~clk;
    always @(posedge clk) n <= n + 8'd1;
    a_gate: assert property (@(posedge clk iff en) n != 8'd2) else $display("%0t a_gate", $time);
    a_closed: assert property (@(posedge clk iff g2) n != 8'd2) else $display("%0t a_closed", $time);
    a_opened: assert property (@(posedge clk iff g2) n != 8'd3) else $display("%0t a_opened", $time);
    a_seq: assert property (@(posedge clk iff en) n == 8'd4 |-> ##1 n != 8'd5) else $display("%0t a_seq", $time);
    a_neg: assert property (@(negedge clk iff en) n != 8'd5) else $display("%0t a_neg", $time);
    a_later: assert property (@(posedge clk iff en) n != 8'd6) else $display("%0t a_later", $time);
    a_ungated: assert property (@(posedge clk) n != 8'd2) else $display("%0t a_ungated", $time);
    initial begin
        $assertoff(0, tb.a_gate, tb.a_closed, tb.a_opened, tb.a_seq, tb.a_neg, tb.a_later, tb.a_ungated);
        repeat (3) @(posedge clk);
        // the tick of 25 (sampled n = 2): gate open for a_gate, closed for a_closed
        $vpi_enable(1);
        @(posedge clk);
        // the tick of 35 (n = 3): the gate was closed at the edge and opens before $asserton
        g2 = 1'b1;
        $vpi_enable(2);
        @(posedge clk);
        // the tick of 45 (n = 4): a sequence on a gated clock
        $vpi_enable(3);
        @(negedge clk);
        // the negedge of 50 (n = 5)
        $vpi_enable(4);
        @(posedge clk);
        @(posedge clk);
        // the tick of 65 (n = 6), turned on one step later: not checked
        #1 $vpi_enable(5);
        #30 $display("done");
        $finish;
    end
endmodule
