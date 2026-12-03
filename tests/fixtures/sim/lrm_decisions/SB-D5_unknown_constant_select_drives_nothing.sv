`timescale 1ns / 1ns
// Decision SB-D5: a constant select whose index or base has x or z bits
// writes nothing, so a continuous assignment through one drives no bit of its
// net (the net keeps its other drivers' values, or z) and leaves a variable
// unwritten; its right-hand side is still evaluated. IEEE 1800-2009 11.5.1
// L15785-15786: "a part-select that is x or z shall yield the value x when
// read and shall have no effect on the data stored when written"; 7.4.6
// L8237: "Writing to an array with an invalid index shall perform no
// operation."
module tb;
    localparam logic [1:0] UNKNOWN = 2'bx1;
    localparam logic [2:0] UBASE = 3'b1z0;
    logic a = 1'b1;
    logic [3:0] v;
    wire [3:0] n;
    wire [7:0] p;
    wire [3:0] e [2];
    assign v[UNKNOWN] = a;
    assign n[UNKNOWN] = a;
    assign n[3] = 1'b0;
    assign p[UBASE +: 2] = 2'b11;
    assign p[0] = 1'b1;
    assign e[UNKNOWN[1]] = 4'b1010;
    initial #1 $display("v=%b n=%b p=%b e0=%b e1=%b", v, n, p, e[0], e[1]);
endmodule
