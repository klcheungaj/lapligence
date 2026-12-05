`timescale 1ns/1ns
// Nets whose every bit has one strong, undelayed driver, driven in parts:
// continuous assignments of disjoint slices, output ports of child
// instances, a generate loop and gates. Readers: continuous assignments,
// child input ports (alias views of slices), and waiting processes.
module inv4 (input wire [3:0] i, output wire [3:0] o);
  assign o = ~i;
endmodule

module low_pass (input wire [1:0] i, output wire [1:0] o);
  assign o = i;
endmodule

module tb;
  logic [7:0] a;
  logic en;
  // Two assignments of disjoint slices.
  wire [7:0] slices;
  assign slices[3:0] = a[3:0];
  assign slices[7:4] = a[7:4] ^ 4'b0101;
  // Two child outputs.
  wire [7:0] ported;
  inv4 u0 (.i(a[3:0]), .o(ported[3:0]));
  inv4 u1 (.i(a[7:4]), .o(ported[7:4]));
  // A generate loop, one bit per iteration.
  wire [7:0] reversed;
  for (genvar k = 0; k < 8; k++) begin : g
    assign reversed[k] = a[7 - k];
  end
  // Gates.
  wire [1:0] gated;
  and g0 (gated[0], a[0], a[1]);
  xor g1 (gated[1], a[2], a[3]);
  // A driver that turns its slice off.
  wire [3:0] released;
  assign released[1:0] = en ? a[1:0] : 2'bzz;
  assign released[3:2] = a[3:2];
  // Readers: an assignment of the whole net, a child port reading a slice
  // through its view, and processes waiting on the nets.
  wire [7:0] sum;
  assign sum = slices + ported;
  wire [1:0] passed;
  low_pass p (.i(slices[5:4]), .o(passed));
  integer slices_changes = 0, released_changes = 0;
  always @(slices) slices_changes = slices_changes + 1;
  always @(released) released_changes = released_changes + 1;

  task show;
    $display("%0t slices=%b ported=%b reversed=%b gated=%b released=%b sum=%h passed=%b",
             $time, slices, ported, reversed, gated, released, sum, passed);
  endtask

  initial begin
    #1 show;
    a = 8'h00;
    en = 1'b1;
    #1 show;
    a = 8'h5c;
    #1 show;
    a = 8'b1x0z_01x1;
    #1 show;
    en = 1'b0;
    #1 show;
    a = 8'hff;
    en = 1'bx;
    #1 show;
    en = 1'b1;
    a = 8'h0f;
    #1 show;
    $display("changes slices=%0d released=%0d", slices_changes, released_changes);
    $finish;
  end
endmodule
