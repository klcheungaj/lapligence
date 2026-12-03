`timescale 1ns / 1ns
// Processes whose longest static prefixes share bits stay two drivers: two
// always procedures write s[1], one writes t through a run-time index while
// another writes t[3], and u[5:2] overlaps u[3:0]. See readme.md.
module tb;
    bit clk;
    logic [7:0] d = 8'h3c;
    logic [1:0] i = 2'd1;
    logic [7:0] s [4];
    logic [7:0] t [4];
    logic [7:0] u;
    always @(posedge clk) s[1] <= d;
    always @(negedge clk) s[1] <= ~d;
    always @(posedge clk) t[i] <= d;
    always @(posedge clk) t[3] <= ~d;
    always @(posedge clk) u[3:0] <= d[3:0];
    always @(negedge clk) u[5:2] <= d[7:4];
    initial begin
        #1 clk = 1'b1;
        #1 $display("s=%h t=%h %h u=%b", s[1], t[1], t[3], u);
        clk = 1'b0;
        #1 $display("s=%h u=%b", s[1], u);
        $finish;
    end
endmodule
