`timescale 1ns/1ns
// Conditionals whose condition is a parameter comparison, in a continuous
// assignment, two always_comb procedures (one with a default assignment) and
// an always @* procedure.
module tb;
  parameter int DIV = 1;
  logic [3:0] phase = 4'd0;
  logic [3:0] count = 4'd0;
  logic en;
  logic sel;
  logic [3:0] mix;
  logic [3:0] star;
  assign en = (DIV == 1) ? 1'b1 : (phase % DIV == 0);
  always_comb sel = (DIV != 1) ? phase[0] : count[1];
  always_comb begin
    mix = count;
    if (DIV == 1) mix = mix + 4'd1;
    else mix = phase;
  end
  always @* star = (DIV == 1) ? 4'd7 : phase;
  initial begin
    repeat (4) begin
      #1 phase = phase + 4'd1;
      #1 $display("%0t en %b sel %b mix %0d star %0d", $time, en, sel, mix, star);
      count = count + 4'd1;
      #1 $display("%0t en %b sel %b mix %0d star %0d", $time, en, sel, mix, star);
    end
    $finish;
  end
endmodule
