// llg-test-fixture: tests/fixtures/sim/frame_cells/static_block_vars.sv
// Variables of a clock domain member's block are static (6.21): they keep
// their values from one turn to the next, read before they are written, so
// they are module storage and no local cell of the turn.
`timescale 1ns / 1ns
module tb;
    logic clk = 1'b0;
    logic [7:0] q = 8'h00;
    always @(posedge clk) begin
        int cnt;
        logic [7:0] last;
        cnt = cnt + 1;
        q <= last ^ 8'(cnt);
        last = 8'(cnt * 3);
    end
    initial begin
        for (int c = 0; c < 5; c++) begin
            #1 clk = 1'b1;
            #1 clk = 1'b0;
            $display("c%0d q=%h", c, q);
        end
        $finish(0);
    end
endmodule
