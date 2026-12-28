// llg-test-fixture: tests/fixtures/sim/frame_cells/fork_capture.sv
// A `fork ... join_none` branch that reads its block's automatics keeps them
// alive after the block ends; the automatics of a sibling block that no
// branch reads are initialized at each entry like any other.
`timescale 1ns / 1ns
module tb;
    int q[$];
    initial begin
        q.push_back(1);
        for (int i = 0; i < 3; i++) begin
            automatic int captured = i * 10;
            automatic logic [99:0] wide_captured = {4'h0, i, 64'h0};
            fork
                begin
                    #(captured % 7 + 1);
                    $display("%0t branch captured=%0d wide=%h", $time, captured,
                             wide_captured[99:64]);
                end
            join_none
            captured = captured + 1;
        end
        for (int j = 0; j < 2; j++) begin
            automatic int plain = j + 100;
            automatic logic [99:0] wide_plain;
            $display("%0t plain=%0d wide=%h", $time, plain, wide_plain[3:0]);
            plain = plain + 1;
            wide_plain = {68'h0, plain};
        end
        #20;
        $display("%0t done q=%0d", $time, q.size());
    end
endmodule
