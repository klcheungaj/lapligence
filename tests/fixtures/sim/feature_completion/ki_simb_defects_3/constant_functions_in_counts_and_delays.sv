`timescale 1ns / 1ns
// Replication counts and delays of constant system and constant function
// calls (IEEE 1800-2009 11.2.1, 11.4.12.1, 20.6, 20.7, 20.8, 13.4.3): the
// frontend folds them, as it folds constant selects. A delay of a variable
// is still evaluated at run time. See readme.md.
module tb;
    localparam int W = 12;
    localparam int N = 5;
    typedef logic [7:0] byte_t;
    byte_t arr [3:0][1:2];
    function automatic int twice(int v);
        return 2 * v;
    endfunction
    logic x = 1'b1;
    logic [1:0] y = 2'b10;
    int dyn = 3;
    wire [$clog2(W)-1:0] rep;
    wire [2*$bits(byte_t)-1:0] rep_bits;
    wire [7:0] rep_size;
    wire [7:0] rep_dims;
    wire [7:0] rep_fn;
    wire [7:0] rep_ones;
    wire [7:0] rep_bounds;
    wire dly_cl;
    wire dly_fn;
    wire dly_rt;
    assign rep = {$clog2(W){x}};
    assign rep_bits = {$bits(byte_t){y}};
    assign rep_size = {$size(arr, 2){y}};
    assign rep_dims = {$unpacked_dimensions(arr){y}};
    assign rep_fn = {twice(2){y}};
    assign rep_ones = {$countones(4'b1011){x}};
    assign rep_bounds = {$high(arr) + $low(arr, 2) - 1{y}};
    assign #($clog2(W)) dly_cl = x;
    assign #(twice(3)) dly_fn = x;
    assign #($rtoi(2.7)) dly_rt = x;
    initial begin
        #1 $display("%0t rep=%b bits=%b size=%b dims=%b fn=%b ones=%b bounds=%b", $time, rep,
                    rep_bits, rep_size, rep_dims, rep_fn, rep_ones, rep_bounds);
        #($clog2(W)) $display("%0t clog2 delay", $time);
        #($bits(byte_t)) $display("%0t bits delay", $time);
        #($size(arr)) $display("%0t size delay", $time);
        #(twice(N)) $display("%0t function delay", $time);
        #($countones(4'b0111)) $display("%0t countones delay", $time);
        #($clog2(W) * 2 + $increment(arr)) $display("%0t expression delay", $time);
        #(dyn) $display("%0t variable delay", $time);
        x = 1'b0;
        #1 $display("%0t dly_cl=%b dly_fn=%b dly_rt=%b", $time, dly_cl, dly_fn, dly_rt);
        #2 $display("%0t dly_cl=%b dly_fn=%b dly_rt=%b", $time, dly_cl, dly_fn, dly_rt);
        #2 $display("%0t dly_cl=%b dly_fn=%b dly_rt=%b", $time, dly_cl, dly_fn, dly_rt);
        #2 $display("%0t dly_cl=%b dly_fn=%b dly_rt=%b", $time, dly_cl, dly_fn, dly_rt);
        $finish;
    end
endmodule
