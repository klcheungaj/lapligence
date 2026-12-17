// Decision T1-D15: pending combinational processes with no dependency between
// them are evaluated in the order they were woken, the order of the writes.
// The updates of one nonblocking batch are writes in the order their
// statements were executed, whatever else observes their targets. Here five
// always @* procedures of one level of the logic write r, each from one
// register, so r keeps the value of the procedure evaluated last: the reader
// of the register updated last in the batch. The registers differ in what
// else observes them: nothing for b, a cover property for x1, a clocking
// block for x3 and a second writer for x4, and x2 is wider than 64 bits. In
// every step b is updated after the others, and the readers are declared in
// the order of the updates.
//
// IEEE 1800-2009 4.5 (SystemVerilog-1800-2009.txt L3405-3407):
//   "while (region is nonempty) { E = any event from region; remove E from
//   the region;"
// IEEE 1800-2009 4.6 (L3443): "Nonblocking assignment updates shall be
//   performed in the order the statements were executed"
// IEEE 1800-2009 4.7 (L3465-3466):
//   "One source of nondeterminism is the fact that active events can be taken
//   off the Active or Reactive event region and processed in any order."
//
// The text leaves the order of the Active events open; llg chooses the order
// above. Time 0 is left out: a declaration initializer is not a change
// (T0-D1).
`timescale 1ns/1ns
module tb;
  logic clk = 0;
  logic [2:0] step = 0;
  logic [7:0] b = 8'h00, x1 = 8'h00, x3 = 8'h00, x4 = 8'h00;
  logic [64:0] x2 = '0;
  logic [7:0] r;
  always @* r = x1 ^ 8'h0f;
  always @* r = x2[64:57] ^ x2[7:0];
  always @* r = x3 + 8'h03;
  always @* r = x4 - 8'h04;
  always @* r = b ^ 8'hf0;
  cover property (@(posedge clk) x1 != 8'h00);
  clocking cb @(posedge clk);
    input x3;
  endclocking
  initial #1000 x4 = 8'h00;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    step <= step + 3'd1;
    case (step)
      3'd0: begin x1 <= 8'h11; b <= 8'h22; end
      3'd1: begin x2 <= {8'h12, 49'd0, 8'h34}; b <= 8'h55; end
      3'd2: begin x3 <= 8'h77; b <= 8'h88; end
      3'd3: begin x4 <= 8'hbb; b <= 8'hcc; end
      3'd4: begin x1 <= 8'h21; x3 <= 8'h31; b <= 8'h41; end
      default: ;
    endcase
  end
  always @(negedge clk) if ($time > 0) $display("%0t r=%h", $time, r);
  initial #52 $finish;
endmodule
