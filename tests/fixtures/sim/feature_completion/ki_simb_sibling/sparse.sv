// Iterations whose sources are storage of their own (a register per
// iteration, each loaded at another time) and iterations reading one shared
// vector. Each output changes when its own source does, and a waiter on one
// bit of either sees only that bit's changes.
`timescale 1ns / 1ps
module tb;
  logic clk = 1'b0;
  logic [7:0] load = 8'h00;
  logic [7:0] d;
  logic [7:0] shared;
  wire  [7:0] own_w;
  wire  [7:0] shared_w;

  for (genvar i = 0; i < 8; i++) begin : gen_bit
    logic r;
    always_ff @(posedge clk) begin
      if (load[i]) begin
        r <= d[i];
      end
    end
    assign own_w[i]    = ~r;
    assign shared_w[i] = shared[i] ^ shared[(i+1)%8];
  end

  int changes = 0;
  int shared_changes = 0;
  always @(own_w[3]) changes++;
  always @(shared_w[3]) shared_changes++;

  initial begin
    d = 8'hff;
    shared = 8'h00;
    for (int i = 0; i < 8; i++) begin
      load = 8'h01 << i;
      #1 clk = 1'b1;
      #1 clk = 1'b0;
      $display("%0d own=%b shared=%b", i, own_w, shared_w);
      shared[i] = 1'b1;
    end
    load = 8'hff;
    d = 8'h5a;
    #1 clk = 1'b1;
    #1 clk = 1'b0;
    shared = 8'hx3;
    #1 $display("8 own=%b shared=%b changes=%0d shared_changes=%0d", own_w, shared_w, changes,
                shared_changes);
    $finish;
  end
endmodule
