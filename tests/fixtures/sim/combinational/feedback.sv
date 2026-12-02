`timescale 1ns/1ns
// Combinational loops: the members of a loop are evaluated until none of
// them changes, before the logic behind the loop.
module tb;
  logic s, r, en;
  logic [3:0] d;
  // A cross-coupled latch of two continuous assignments.
  wire q, qn;
  assign q = ~(r | qn);
  assign qn = ~(s | q);
  // Behind the loop.
  wire both = q & qn;
  integer both_changes = 0;
  always @(both) both_changes = both_changes + 1;
  // A continuous assignment whose target is one of its operands.
  logic [3:0] held;
  assign held = en ? d : held;
  wire [3:0] next = held + 4'd1;

  initial begin
    s = 1'b0; r = 1'b0; en = 1'b1; d = 4'd5;
    #10 s = 1'b1;
    #10 s = 1'b0; en = 1'b0; d = 4'd9;
    #10 r = 1'b1;
    #10 r = 1'b0; en = 1'b1;
  end
  initial begin
    repeat (5) begin
      #5 $display("%0t q=%b qn=%b both=%b changes=%0d held=%0d next=%0d",
                  $time, q, qn, both, both_changes, held, next);
      #5;
    end
    $finish;
  end
endmodule
