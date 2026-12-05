// llg-test-fixture: tests/fixtures/sim/frame_cells/array_reads.sv
// Locals of bodies that read unpacked array elements: a loop index and an
// accumulator of a function a clocked procedure calls, a function whose
// locals index an array and select a bit of the element read, an unknown
// index, and a bit select out of range.
`timescale 1ns / 1ns
module tb;
    logic clk = 1'b0;
    logic [7:0] mem [0:3];
    logic [7:0] taps [0:3];
    logic [9:0] sum_q;
    logic [3:0] bits_q;

    // Bit `b` of each cell, by cell.
    function automatic logic [3:0] column(input int unsigned b);
        logic [3:0] picked;
        int unsigned k;
        picked = 4'b0000;
        for (k = 0; k < 4; k++) begin
            picked[k] = mem[k][b];
        end
        return picked;
    endfunction

    function automatic logic [7:0] fetch(input logic [1:0] at);
        logic [7:0] word;
        word = mem[at];
        return word;
    endfunction

    // A loop index and an accumulator over two tables, as a tap sum.
    function automatic logic [9:0] total();
        logic [9:0] acc;
        acc = 10'd0;
        for (int i = 0; i < 4; i++) begin
            acc = acc + 10'(mem[i]) + 10'(taps[3 - i]);
        end
        return acc;
    endfunction

    always_ff @(posedge clk) begin
        sum_q <= total();
        bits_q <= column(1);
    end

    initial begin
        for (int i = 0; i < 4; i++) begin
            mem[i] = 8'(8'h11 * (i + 1));
            taps[i] = 8'(i);
        end
        #1 clk = 1'b1;
        #1 $display("sum %0d bits %b", sum_q, bits_q);
        mem[2] = 8'hff;
        clk = 1'b0;
        #1 clk = 1'b1;
        #1 $display("sum %0d bits %b", sum_q, bits_q);
        $display("fetch %h %h %h", fetch(2'd3), fetch(2'bx1), fetch(2'd2));
        $display("column %b %b", column(0), column(9));
        $finish(0);
    end
endmodule
