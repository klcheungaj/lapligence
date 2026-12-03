`timescale 1ns / 1ns
// A constant select whose index has unknown bits writes nothing (IEEE
// 1800-2009 11.5.1), so n[UNKNOWN] drives no bit of n: n keeps z where no
// other driver drives it. The same select of the variable v writes nothing
// at run time, so v stays x.
module tb;
    localparam logic [1:0] UNKNOWN = 2'bx1;
    logic [3:0] v;
    wire [3:0] n;
    logic a = 1'b1;
    assign v[UNKNOWN] = a;
    assign n[UNKNOWN] = a;
    assign n[3] = 1'b0;
    initial #1 $display("v=%b n=%b", v, n);
endmodule
