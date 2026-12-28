// llg-test-fixture: tests/fixtures/sim/frame_cells/block_disable.sv
// Blocks whose wide automatics are live when the block is left early: a
// loop body disabled from inside it, a block disabled from another process
// while its process waits in it, a fork branch killed by `disable fork`
// inside its nested blocks, and `$finish` inside a block. The queue method
// keeps the process's own top-level locals out of the proof.
`timescale 1ns / 1ns
module tb;
    logic clk = 1'b0;
    always #5 clk = ~clk;
    int q[$];
    int hits;

    initial begin : driver
        q.push_back(3);
        for (int i = 0; i < 4; i++) begin : step
            automatic logic [199:0] wide = {8'(unsigned'(i)), 192'h0} | 200'h5;
            automatic logic [7:0] narrow = 8'(unsigned'(i * 3));
            @(posedge clk);
            if (i == 1) disable step;
            wide = wide + 1;
            $display("%0t step i=%0d wide=%h.%h narrow=%0d", $time, i, wide[199:192], wide[7:0],
                     narrow);
        end
        begin : waiting
            automatic logic [99:0] held = 100'h3;
            $display("%0t waiting held=%h", $time, held[7:0]);
            @(posedge clk);
            @(posedge clk);
            $display("%0t not reached", $time);
        end
        $display("%0t after waiting q=%0d", $time, q.size());
        fork
            begin : branch
                automatic logic [149:0] keep = 150'h7;
                repeat (3) begin
                    automatic logic [79:0] loop = 80'h1;
                    @(posedge clk);
                    hits = hits + 1;
                    loop = loop + keep[79:0];
                    $display("%0t branch keep=%h loop=%h", $time, keep[7:0], loop[7:0]);
                end
            end
        join_none
        #7;
        disable fork;
        $display("%0t killed hits=%0d", $time, hits);
        begin
            automatic logic [299:0] last = 300'h9;
            $display("%0t finish last=%h", $time, last[7:0]);
            $finish;
            $display("%0t not reached", $time);
        end
    end

    initial begin
        #40;
        disable tb.driver.waiting;
    end
endmodule
