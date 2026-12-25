// Elements of a two-dimensional event array of 3 x 2000 events, which keeps
// them on use, and of a small one: waits, triggers, a `ref` argument, an
// element assignment that makes two elements one synchronization object,
// `.triggered` and element comparison.
`timescale 1ns / 1ns
module tb;
    parameter int R = 3;
    parameter int C = 2000;
    event b2 [R][C];
    event d2 [1:0][4:1];
    int hits;

    task automatic fire(ref event e);
        -> e;
    endtask

    task automatic wait_on(input int r, input int c);
        @(b2[r][c]);
        hits += 1;
        $display("%0t: woke b2[%0d][%0d]", $time, r, c);
    endtask

    initial begin
        fork
            wait_on(2, C - 1);
            wait_on(0, 0);
            wait_on(1, 7);
            begin
                @(d2[0][4]);
                $display("%0t: woke d2[0][4]", $time);
            end
        join_none
        #1 -> b2[2][C - 1];
        #1 fire(b2[0][0]);
        #1 b2[1][8] = b2[1][7];
        -> b2[1][8];
        #1 -> d2[0][4];
        #1 begin
            static int r = 1, c = 9;
            fork
                begin
                    wait (b2[r][c].triggered);
                    $display("%0t: triggered b2[%0d][%0d]", $time, r, c);
                end
            join_none
            #1 -> b2[r][c];
        end
        #1 $display("hits=%0d same=%0d diff=%0d", hits, b2[1][8] == b2[1][7], b2[0][1] == b2[0][2]);
        $finish;
    end
endmodule
