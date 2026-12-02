`timescale 1ns / 1ns
// Two continuous assignments drive bit 3 of one net through parameter
// selects (K +: 2 is 3:2, K + 1 is 3): the net resolves both drivers
// there (IEEE 1800-2009 6.6.1), a real multiple-driver case.
module tb;
    localparam int K = 2;
    wire [7:0] n;
    logic [1:0] a = 2'b10;
    logic b = 1'b0;
    assign n[K +: 2] = a;
    assign n[K + 1] = b;
    assign n[1:0] = 2'b01;
    initial #1 $display("n=%b", n);
endmodule
