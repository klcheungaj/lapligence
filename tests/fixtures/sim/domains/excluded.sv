// Clock domains: processes on the clock that stay out of its domain, next to
// members. Out of the domain: an `iff` qualifier, a delay in the body, a
// blocking store another process reads, a call of a function that stores
// into a module variable, and a named event trigger. The clock divider
// stores the clock of another domain with a blocking store, so it is no
// member either; the processes on the divided clock form a domain of their
// own. The processes that are no members only store; a process on the other
// edge prints what they stored, so the output does not depend on their order.
`timescale 1ns/1ns
module tb;
  bit clk;
  logic en = 0;
  logic [3:0] d = 0, t = 0, q, q2, count = 0;
  logic [3:0] gated = 0, delayed = 0, events = 0, divided = 0;
  bit div;
  event ev;

  function automatic void bump();
    count = count + 4'd1;
  endfunction

  always @(posedge clk) $display("%0t member1 d=%0d", $time, d);
  always @(posedge clk iff en) gated <= gated + 4'd1;
  always @(posedge clk) begin
    #1 delayed <= d;
  end
  always @(posedge clk) t = d + 4'd1;
  always @(posedge clk) bump();
  always @(posedge clk) ->ev;
  always @(ev) events <= events + 4'd1;
  always @(posedge clk) div = ~div;
  always @(posedge div) divided <= divided + 4'd1;
  always @(posedge div) $display("%0t div member divided=%0d", $time, divided);
  always @(posedge clk) q <= d;
  always @(posedge clk) begin
    q2 <= q;
    $display("%0t member2 q=%0d q2=%0d", $time, q, q2);
  end
  always @(negedge clk)
    $display("%0t reader t=%0d count=%0d gated=%0d delayed=%0d events=%0d div=%b divided=%0d",
             $time, t, count, gated, delayed, events, div, divided);
  initial begin
    repeat (5) begin
      #5 clk = 1'b1;
      #5 clk = 1'b0;
      d = d + 4'd3;
      en = ~en;
    end
    #5 $display("%0t end q=%0d q2=%0d", $time, q, q2);
    $finish;
  end
endmodule
