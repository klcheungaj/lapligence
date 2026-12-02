// RTL-105, decision SB-D2: `assign a[i] = x` selects through a variable
// (IEEE 1800-2009 10.2, Table 10-1), beside a continuous assignment to `a[0]`.
module tb;
    logic [7:0] a [0:3];
    logic [7:0] x, y;
    int i;
    assign a[i] = x;
    assign a[0] = y;
    initial begin #1 $display("%h", a[0]); $finish(0); end
endmodule
