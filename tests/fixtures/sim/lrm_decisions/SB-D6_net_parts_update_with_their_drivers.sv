// Decision SB-D6: a net whose every bit has one strong, undelayed driver
// changes when one of its drivers changes, as a net driven whole by one
// continuous assignment does: the bits a driver drives take its value when
// the driver is evaluated, not when the drivers of a net with several
// drivers of a bit are resolved together at the end of the pass (S2-D11).
// Here `bus` is driven in two parts and `whole` by one assignment of the
// same value; a design process behind a continuous assignment of the clock
// reads both in the edge in which a testbench process wrote their sources,
// and finds them equal at every edge; both change once per edge.
//
// IEEE 1800-2009 6.6.1 (SystemVerilog-1800-2009.txt L4768):
//   "A wire net can be used for nets that are driven by a single gate or
//   continuous assignment."
// IEEE 1800-2009 4.9.1 (L3507-3509):
//   "A continuous assignment statement (see 10.3) corresponds to a process,
//   sensitive to the source elements in the expression. When the value of
//   the expression changes, it causes an active update event to be added to
//   the event region, using current values to determine the target."
// IEEE 1800-2009 4.7 (L3465-3466):
//   "One source of nondeterminism is the fact that active events can be taken
//   off the Active or Reactive event region and processed in any order."
//
// The text leaves the order of these Active events open; llg updates a net
// with one driver per bit at its driver's evaluation, so a net driven in
// parts reads like one driven whole.
`timescale 1ns/1ns
module tb;
  logic clk = 1'b0;
  logic [3:0] lo = 4'd0;
  logic [3:0] hi = 4'd0;
  wire cw;
  assign cw = clk;
  wire [7:0] bus;
  assign bus[3:0] = lo;
  assign bus[7:4] = hi;
  wire [7:0] whole;
  assign whole = {hi, lo};
  int bus_changes, whole_changes;
  always @(bus) if ($time > 0) bus_changes++;
  always @(whole) if ($time > 0) whole_changes++;
  always @(posedge cw) $display("%0t same=%b", $time, bus === whole);
  always #1 clk = ~clk;
  initial begin
    repeat (4) begin
      @(posedge clk);
      lo = lo + 4'd1;
      hi = hi + 4'd2;
    end
    #1 $display("bus=%h whole=%h changes %0d %0d", bus, whole, bus_changes, whole_changes);
    $finish;
  end
endmodule
