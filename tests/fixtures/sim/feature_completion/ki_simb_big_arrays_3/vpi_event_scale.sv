// A static event array of N elements in a model that keeps the VPI catalog:
// the catalog describes the array once and its elements are stored on use,
// so the generated model does not grow with N, up to N = 2^24 + 1.
`timescale 1ns / 1ns
module tb;
    parameter int N = 4097;
    event e [N];
    initial begin
        fork
            begin
                @(e[N - 1]);
                $display("woke e[%0d]", N - 1);
            end
        join_none
        #1 -> e[N - 1];
        #1 $finish;
    end
endmodule
