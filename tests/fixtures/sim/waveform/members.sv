// llg-test-fixture: tests/fixtures/sim/waveform/members.sv
// `llg --wave` records the stores of combinational members: slices of one
// vector from a generate loop, a chain through an instance and a reader of
// parts of both.
`timescale 1ns/1ps
module wave_stage(input logic [3:0] a, output logic [3:0] y);
    assign y = a + 4'd1;
endmodule

module tb;
    logic [3:0] src;
    logic [7:0] bus;
    wire [3:0] chained;
    logic [7:0] whole;
    genvar i;
    for (i = 0; i < 2; i++) begin : g
        localparam logic [3:0] I = i;
        assign bus[i*4 +: 4] = src ^ I;
    end
    wave_stage stage(.a(bus[3:0]), .y(chained));
    assign whole = {chained, bus[7:4]};
    initial begin
        src = 4'h0;
        #1 src = 4'h5;
        #1 src = 4'bx01z;
        #1 src = 4'h5;
        #1 $display("whole=%h", whole);
        $finish(0);
    end
endmodule
