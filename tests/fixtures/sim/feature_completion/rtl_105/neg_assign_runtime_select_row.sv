// RTL-105, decision SB-D2: `assign rows[1][i] = x` selects through a
// variable below a constant row (IEEE 1800-2009 10.2, Table 10-1), beside a
// procedural write of `rows[1][2]`.
module tb;
    logic [7:0] rows [0:1][0:2];
    logic [7:0] x;
    int i;
    assign rows[1][i] = x;
    initial begin
        rows[1][2] = 8'h00;
        #1 $display("%h", rows[1][2]);
        $finish(0);
    end
endmodule
