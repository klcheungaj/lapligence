// A VPI application reaches the elements of named event arrays that the
// catalog describes once: `sm` (4 declared events), `big` (5000 events
// stored on use), `grid` (3 x 2000) and `blk.be` (5000, in a named block).
// Each element is a vpiNamedEvent made when it is asked for (decision
// A19-D69); `big[5]` is assigned `big[6]`, so both name one synchronization
// object.
`timescale 1ns / 1ns
module tb;
    event sm [1:4];
    event big [5000];
    event grid [3][2000];
    initial begin : blk
        event be [5000];
        fork
            begin
                @(grid[2][1999]);
                $display("%0t: woke grid[2][1999]", $time);
            end
            begin
                @(big[6]);
                $display("%0t: woke big[6]", $time);
            end
            begin
                @(be[4999]);
                $display("%0t: woke be[4999]", $time);
            end
            begin
                @(sm[4]);
                $display("%0t: woke sm[4]", $time);
            end
        join_none
        #1 big[5] = big[6];
        $elements;
        #1 -> grid[2][1999];
        -> be[4999];
        -> sm[1];
        #1 $display("%0t: done", $time);
        $finish;
    end
endmodule
