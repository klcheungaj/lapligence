`timescale 1ns / 1ns
// Processes that each write different constant elements or bits of one
// array drive disjoint longest static prefixes (IEEE 1800-2009 11.5.3), so
// none of them is a second driver of what another writes: one always_comb
// writes q[0], the always_ff of each genvar g writes q[g], and two always_ff
// split the bits of p. No multi-driver warning. See readme.md.
module tb;
    localparam int N = 4;
    bit clk;
    logic [7:0] d [N];
    logic [7:0] q [N];
    logic [7:0] r [N][2];
    logic [7:0] p;
    always_comb q[0] = d[0];
    for (genvar g = 1; g < N; g++) begin : stage
        always_ff @(posedge clk) q[g] <= d[g];
    end
    for (genvar g = 0; g < N; g++) begin : rows
        always_ff @(posedge clk) begin
            r[g][0] <= d[g];
            r[g][1] <= ~d[g];
        end
    end
    always_ff @(posedge clk) p[3:0] <= d[1][3:0];
    always_ff @(posedge clk) p[7:4] <= d[2][7:4];
    initial begin
        foreach (d[i]) d[i] = 8'(16 * i + i + 1);
        #1 clk = 1'b1;
        #1 $display("q=%h %h %h %h p=%h", q[0], q[1], q[2], q[3], p);
        $display("r=%h %h %h %h", r[0][0], r[1][1], r[2][0], r[3][1]);
        d[0] = 8'h55;
        #1 $display("q0=%h", q[0]);
        $finish;
    end
endmodule
