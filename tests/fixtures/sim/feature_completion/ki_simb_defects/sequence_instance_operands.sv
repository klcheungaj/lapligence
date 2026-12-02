`timescale 1ns / 1ps
// Named sequence instances with arguments as operands of `|->` and `|=>`
// (IEEE 1800-2009 16.8, 16.8.1, 16.8.2, 16.13.6): antecedent, consequent,
// nested instances, a local variable formal, a typed formal, an expression
// actual, an instance without arguments, a multi-cycle body, an instance in
// a named property, and a cover. See readme.md.
module tb;
  logic clk = 1'b0;
  logic [7:0] a = 8'd0;
  logic [7:0] b = 8'd0;

  sequence s_is(x, v);
    x == v;
  endsequence
  sequence s_nest(y);
    s_is(y, 8'd6);
  endsequence
  sequence s_loc(local input logic [7:0] w);
    a == w;
  endsequence
  sequence s_typed(logic [7:0] t);
    t == 8'd2;
  endsequence
  sequence s_none;
    a == 8'd1;
  endsequence
  sequence s_two(x);
    x == 8'd3 ##1 x == 8'd4;
  endsequence
  property p_in(z);
    s_is(z, 8'd8) |-> b == 8'd1;
  endproperty

  always #5 clk = ~clk;
  always @(posedge clk) begin
    a <= a + 8'd1;
    b <= b + 8'd10;
  end

  p_ant : assert property (@(posedge clk) s_is(a, 8'd3) |-> b == 8'd99)
    else $display("%0t p_ant fail a=%0d", $time, a);
  p_con : assert property (@(posedge clk) a == 8'd4 |-> s_is(b, 8'd99))
    else $display("%0t p_con fail b=%0d", $time, b);
  p_nxt : assert property (@(posedge clk) s_is(a, 8'd5) |=> s_is(a, 8'd99))
    else $display("%0t p_nxt fail a=%0d", $time, a);
  p_nest : assert property (@(posedge clk) s_nest(a) |-> b == 8'd99)
    else $display("%0t p_nest fail a=%0d", $time, a);
  p_loc : assert property (@(posedge clk) s_loc(8'd7) |-> b == 8'd99)
    else $display("%0t p_loc fail a=%0d", $time, a);
  p_typed : assert property (@(posedge clk) s_typed(a) |-> b == 8'd99)
    else $display("%0t p_typed fail a=%0d", $time, a);
  p_expr : assert property (@(posedge clk) s_is(a + 8'd1, 8'd10) |-> b == 8'd99)
    else $display("%0t p_expr fail a=%0d", $time, a);
  p_none : assert property (@(posedge clk) s_none |-> b == 8'd99)
    else $display("%0t p_none fail a=%0d", $time, a);
  p_two : assert property (@(posedge clk) s_two(a) |-> b == 8'd99)
    else $display("%0t p_two fail a=%0d", $time, a);
  p_prop : assert property (@(posedge clk) p_in(a))
    else $display("%0t p_prop fail a=%0d", $time, a);
  p_pass : assert property (@(posedge clk) s_is(a, 8'd2) |-> s_is(b, 8'd20))
    else $display("%0t p_pass fail a=%0d", $time, a);
  c_ant : cover property (@(posedge clk) s_is(a, 8'd6) |-> s_is(b, 8'd60))
    $display("%0t c_ant hit a=%0d", $time, a);

  initial begin
    repeat (11) @(negedge clk);
    $display("done");
    $finish;
  end
endmodule
