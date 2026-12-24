// Automatic arrays of 2^32 cells, more than 2^31 - 1 elements: a task's
// local and a function's input formal. Their cells are numbered in 64 bits
// and stored only once written, as for a static array of that size; the
// formal is a copy of its actual.
`timescale 1ns / 1ns
module tb;
    typedef bit big_t [0:65535][0:65535];
    big_t g;
    function automatic int probe(input big_t a, input int i);
        a[i][i] = 1'b1;
        return int'(a[65535][65535]) + 2 * int'(a[i][i]) + 4 * int'(a[0][0]);
    endfunction
    task automatic fill(input int i);
        big_t b;
        b[65535][65535] = 1'b1;
        b[i][65535] = 1'b1;
        $display("local %b %b %b %b", b[65535][65535], b[i][65535], b[0][0], b[i][i]);
    endtask
    initial begin
        g[65535][65535] = 1'b1;
        fill(7);
        $display("formal %0d copy %b", probe(g, 5), g[5][5]);
        $finish;
    end
endmodule
