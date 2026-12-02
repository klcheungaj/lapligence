// Function calls as global clocking future sampled value function arguments
// (16.9.4): each call form must agree with the same expression written inline.
module tb;
  logic clk = 0;
  logic [3:0] a = 0;
  int fails_call, fails_inline;
  global clocking @(posedge clk); endclocking
  function automatic logic [3:0] inc(logic [3:0] v); return v + 4'd1; endfunction
  always #5 clk = ~clk;
  always @(negedge clk) a <= a + ((a == 4'd2 || a == 4'd5) ? 4'd2 : 4'd1);
  a_call: assert property (@(posedge clk) $future_gclk(inc(a)) == inc(a) + 4'd1) else fails_call++;
  a_inline: assert property (@(posedge clk) $future_gclk(a + 4'd1) == a + 4'd2) else fails_inline++;
  a_rise: assert property (@(posedge clk) $rising_gclk(inc(a) == 4'd4) |-> a == 4'd2) else $display("%0t rise fail", $time);
  initial begin #100 $display("fails call=%0d inline=%0d", fails_call, fails_inline); $finish; end
endmodule
