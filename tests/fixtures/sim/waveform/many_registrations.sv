// llg-test-fixture: tests/fixtures/sim/waveform/many_registrations.sv
// `llg --wave` registers every cell of a 1,048,576-cell memory and 4,096
// port aliases of one clock; the run must start in seconds.
`timescale 1ns/1ps
module store (
    input logic clk,
    input logic [19:0] addr,
    input logic [7:0] data,
    output logic [7:0] q
);
    logic [7:0] mem [0:(1 << 20) - 1];
    always_ff @(posedge clk) mem[addr] <= data;
    assign q = mem[addr];
endmodule

module tap (input logic clk);
    wire mirror = clk;
endmodule

module tb;
    logic clk = 1'b0;
    logic [19:0] addr = '0;
    logic [7:0] data = 8'd1;
    logic [7:0] q;
    store u_store (.clk(clk), .addr(addr), .data(data), .q(q));
    for (genvar TAP = 0; TAP < 4096; TAP++) begin : g_tap
        tap u_tap (.clk(clk));
    end
    initial begin
        repeat (4) begin
            #1 clk = 1'b1;
            #1 clk = 1'b0;
            $display("t=%0t addr=%0d q=%0d", $time, addr, q);
            addr = addr + 20'd349525;
            data = data + 8'd37;
        end
        $finish;
    end
endmodule
