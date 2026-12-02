// RTL-105, decision SB-D2: `assign a[i] = x` selects an element of a variable
// through a variable, which a continuous assignment target does not take
// (IEEE 1800-2009 10.2, Table 10-1), beside a procedural write of `a[3]`.
module tb;
    logic [7:0] a [0:3];
    logic [7:0] x;
    int i;
    assign a[i] = x;
    initial begin
        a[3] = 8'h00;
        #1 $display("%h", a[3]);
        $finish(0);
    end
endmodule
