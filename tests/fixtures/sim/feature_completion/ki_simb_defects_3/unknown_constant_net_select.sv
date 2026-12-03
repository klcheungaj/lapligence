`timescale 1ns / 1ns
// A constant select whose index or base has unknown bits writes nothing
// (IEEE 1800-2009 11.5.1, 7.4.6), so a net driven through one gets nothing
// from that driver: its bits keep the other drivers' values or z. The
// driver's right-hand side is still evaluated (`calls`). The same selects of
// the variables v and w write nothing at run time, and reading through one
// gives x. See readme.md.
module tb;
    localparam logic [1:0] UNKNOWN = 2'bx1;
    localparam logic [2:0] UBASE = 3'b1z0;
    localparam logic UZ = 1'bz;
    logic a = 1'b1;
    int calls = 0;
    function automatic logic count(input logic x);
        calls++;
        return x;
    endfunction
    // Bit-selects beside a constant driver, alone, and with a call.
    logic [3:0] v;
    wire [3:0] n;
    wire [3:0] r;
    wire [3:0] s;
    assign v[UNKNOWN] = a;
    assign n[UNKNOWN] = a;
    assign n[3] = 1'b0;
    assign r[UNKNOWN] = a;
    assign s[UNKNOWN] = count(a);
    // Indexed part-selects, ascending and descending, of nets and a variable.
    wire [7:0] p;
    wire [7:0] q;
    logic [7:0] w;
    logic [1:0] rd;
    assign p[UBASE +: 2] = 2'b11;
    assign p[1:0] = 2'b01;
    assign q[UBASE -: 3] = 3'b111;
    assign q[7] = 1'b1;
    assign w[UBASE +: 2] = 2'b11;
    // A concatenation part, a packed dimension and a net-array element.
    wire [3:0] c;
    wire m;
    wire [1:0][3:0] d;
    wire [3:0] e [2];
    assign {c[UNKNOWN], m} = {a, a};
    assign c[0] = 1'b0;
    assign d[UNKNOWN][1] = a;
    assign d[0][0] = 1'b1;
    assign e[UZ] = 4'b1010;
    assign e[0][1] = 1'b0;
    initial begin
        #1 $display("v=%b n=%b r=%b s=%b", v, n, r, s);
        $display("p=%b q=%b w=%b", p, q, w);
        $display("c=%b m=%b d=%b e0=%b e1=%b", c, m, d, e[0], e[1]);
        rd = q[UBASE +: 2];
        $display("rd=%b", rd);
        a = 1'b0;
        #1 $display("v=%b n=%b r=%b s=%b c=%b m=%b calls=%0d", v, n, r, s, c, m, calls);
        $finish;
    end
endmodule
