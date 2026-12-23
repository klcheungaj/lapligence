// A null pass statement (`;`) is no action: it starts no process on a pass,
// under every action control (IEEE 1800-2009 16.15.1, 20.12).
`timescale 1ns / 1ns
module tb;
    logic clk = 1'b0;
    logic [7:0] n = 8'd0;
    always #5 clk = ~clk;
    always @(posedge clk) n <= n + 8'd1;
    // Sampled n at the tick of 10 * k + 5 is k.
    a_null: assert property (@(posedge clk) n != 8'd30);
    a_seq_null: assert property (@(posedge clk) n == 8'd2 |=> n != 8'd30);
    c_null: cover property (@(posedge clk) n == 8'd4);
    a_pass: assert property (@(posedge clk) n != 8'd5) $display("%0t a_pass", $time);
        else $display("%0t a_fail", $time);
    initial begin
        $assertpassoff(0, tb.a_null, tb.a_seq_null, tb.a_pass);
        repeat (3) @(posedge clk);
        // the tick of 25 (k = 2)
        $assertpasson(0);
        repeat (2) @(posedge clk);
        // the tick of 45 (k = 4)
        $assertpassoff(0, tb.a_pass);
        $assertfailoff(0, tb.a_pass);
        #30 $display("done");
        $finish;
    end
endmodule
