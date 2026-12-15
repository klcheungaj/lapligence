// Process step limits from each of their sources stop the same process at the
// same step: a clock domain member's turn (8 loop steps and one for the end of
// the turn), the back-edge of a named always block (8 loop steps and one for
// the back-edge) and the loop back-edges of a function and of a process. As
// written, with no limit, every process runs to completion.
`timescale 1ns/1ns
module tb;
  bit clk;
  int turn_acc = 0;
  int acc = 0;
  int spins = 0;
  event never_ev;

  always @(posedge clk) begin
    $display("%0t turn start", $time);
    for (int k = 0; k < 8; k++) turn_acc <= turn_acc + 1;
    $display("%0t turn end", $time);
  end

  always begin : spin
    if (spins == 0) #20;
    $display("%0t spin start", $time);
    for (int k = 0; k < 8; k++) acc = acc + 1;
    spins = spins + 1;
    $display("%0t spin end %0d", $time, spins);
    if (spins == 8) @(never_ev);
    #0;
  end

  function automatic int sum_to(int n);
    int s = 0;
    for (int i = 0; i < n; i++) s += i;
    return s;
  endfunction

  initial begin
    #10 clk = 1'b1;
    #0 clk = 1'b0;
    #0 clk = 1'b1;
    #0 clk = 1'b0;
    #0 clk = 1'b1;
    #0 clk = 1'b0;
    #0 clk = 1'b1;
    #0 clk = 1'b0;
    #0 clk = 1'b1;
    #0 clk = 1'b0;
    #0 clk = 1'b1;
    #0 clk = 1'b0;
  end

  initial begin : loops
    int s;
    #30;
    s = sum_to(acc + 86);
    $display("%0t function sum %0d", $time, s);
    for (int i = 0; i < acc + 86; i++) s += i;
    $display("%0t loop sum %0d", $time, s);
    #10 $display("%0t done acc=%0d turn_acc=%0d", $time, acc, turn_acc);
    $finish;
  end
endmodule
