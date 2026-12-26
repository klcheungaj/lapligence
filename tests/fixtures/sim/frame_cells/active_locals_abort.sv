// llg-test-fixture: tests/fixtures/sim/frame_cells/active_locals_abort.sv
// A model with an asynchronous accept_on: every changing blocking store to a
// local re-evaluates the abort condition, so the locals of a clock domain
// member and of a function only it calls keep the runtime's store.
`timescale 1ns / 1ns
module tb;
    logic clk = 1'b0;
    logic [7:0] din = 8'h00;
    logic [7:0] q = 8'h00;
    int fails = 0;
    int kept = 0;

    function automatic logic [7:0] rev8(input logic [7:0] v);
        logic [7:0] r;
        for (int i = 0; i < 8; i++) begin
            r[i] = v[7 - i];
        end
        return r;
    endfunction

    always @(posedge clk) begin
        q <= rev8(din);
    end

    assert property (@(posedge clk) q == 8'h64 |=> accept_on (din == 8'hff) always [0:1] q != 8'h0e)
    else fails++;

    assert property (@(posedge clk) q == 8'h64 |=> accept_on (din == 8'h95) always [0:1] q != 8'h0e)
    else kept++;

    initial begin
        for (int c = 0; c < 10; c++) begin
            din = 8'(c * 37 + 1);
            #1 clk = 1'b1;
            #1 clk = 1'b0;
            $display("c%0d q=%h", c, q);
        end
        $display("fails %0d kept %0d", fails, kept);
        $finish(0);
    end
endmodule
