// Decision SB-D3: a procedural loop runs to completion however many
// iterations one time step takes. IEEE 1800-2009 12.7.1 L18071-18072: "If
// the result is zero, the for-loop shall exit. If it is not zero, the
// for-loop shall execute its associated statement(s) and then perform step
// c)."; only a procedure that never lets time advance deadlocks (9.2.2.1
// L11135-11136). The text sets no bound on the work of one time step; llg
// formerly stopped a process after 10,000,000 loop iterations in one.
`timescale 1ns / 1ns
module tb;
    longint sum = 0;
    int i;
    initial begin
        #5;
        for (i = 0; i < 10500000; i++) begin
            sum += longint'(i % 7);
        end
        $display("%0t i=%0d sum=%0d", $time, i, sum);
        $finish;
    end
endmodule
