`timescale 1ns/1ns
// simb-rows: a write finds what observes its storage (waiters, an assertion
// clock, a clocking block's clock and inputs) while 64 other signals gain and
// lose waiters around it.
module tb;
  logic clk = 0;
  logic gate;
  logic [7:0] data;
  logic [7:0] many [0:63];
  int waits, edges, passes;
  always #5 clk = ~clk;
  clocking cb @(posedge clk);
    input data;
  endclocking
  property data_known;
    @(posedge gate) data != 8'hff;
  endproperty
  assert property (data_known) passes = passes + 1;
  else $display("%0t assertion failed data=%0d", $time, data);
  always @(posedge gate) edges = edges + 1;
  for (genvar k = 0; k < 64; k++) begin : waiters
    initial begin
      // Arms at even times, then at odd times after an odd-time write: never
      // in the time step of a write.
      #(2 * (k % 4) + 2);
      @(many[k]) waits = waits + 1;
      #(2 * (k % 3) + 1);
      @(many[k]) waits = waits + 1;
    end
  end
  initial begin
    gate = 0; data = 0; waits = 0; edges = 0; passes = 0;
    for (int i = 0; i < 64; i++) many[i] = 0;
    repeat (4) begin
      #3;
      for (int i = 0; i < 64; i++) many[i] = many[i] + 8'd1;
      data = data + 8'd3;
      gate = 1;
      #1 gate = 0;
    end
    #2 gate = 1;
    #1 $display("%0t waits=%0d edges=%0d passes=%0d data=%0d", $time, waits, edges, passes,
                data);
  end
  initial repeat (3) begin
    @(cb) $display("%0t cb.data=%0d", $time, cb.data);
  end
  initial #40 $finish;
endmodule
