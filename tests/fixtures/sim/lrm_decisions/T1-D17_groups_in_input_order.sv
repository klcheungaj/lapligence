// Decision T1-D17: an intermediate of combinational logic that nothing but
// the logic of its own module instance reads is evaluated as part of the
// logic that reads it (a group), and a write of what any member of a group
// reads wakes the group at that write, at the group's level of the logic.
// Here t is an intermediate of y and u one of w, which also reads z. Two
// groups of one level are evaluated in the order of the first writes of
// their inputs: written x first, y changes first; written z first, w does;
// and so do the waiters on them run. Evaluated one by one, w (which reads z)
// would always change before y (which reads t, a level below) when both
// inputs change in one process turn.
//
// IEEE 1800-2009 4.5 (SystemVerilog-1800-2009.txt L3405-3407):
//   "while (region is nonempty) { E = any event from region; remove E from
//   the region;"
// IEEE 1800-2009 4.7 (L3465-3466):
//   "One source of nondeterminism is the fact that active events can be taken
//   off the Active or Reactive event region and processed in any order."
//
// The text leaves the order of the Active events open; llg chooses the order
// above. Time 0 is left out: until the first Active queue of the run is empty
// every assignment is evaluated on its own (T1-D15, T0-D2).
`timescale 1ns/1ns
module order(input logic [7:0] x, input logic [7:0] z, output logic [7:0] y,
             output logic [7:0] w);
  logic [7:0] t, u;
  assign t = x ^ 8'h5a;
  assign y = t + 8'd1;
  assign u = z | 8'h01;
  assign w = u ^ z;
endmodule

module tb;
  logic [7:0] x, z;
  wire [7:0] y, w;
  order od(.x(x), .z(z), .y(y), .w(w));
  always @(y) if ($time > 0) $display("%0t y=%h", $time, y);
  always @(w) if ($time > 0) $display("%0t w=%h", $time, w);
  initial begin
    x = 8'h12;
    z = 8'h34;
    // x, then z.
    #1 x = 8'h40;
    z = 8'h43;
    // z, then x.
    #1 z = 8'h06;
    x = 8'h99;
    // x alone, and z alone.
    #1 x = 8'h01;
    #1 z = 8'h11;
    #1 $finish;
  end
endmodule
