// A called function's body reads current values in an assertion operand and
// sampled values in a sampled value function argument (decision AC-D1).
`timescale 1ns/1ps
module tb;
  logic clk = 0;
  logic [7:0] m = 0, a = 0;
  logic [7:0] mem [0:3];
  int q_samp[$], q_past[$], q_stable[$], q_arr[$], q_plain[$];
  function automatic logic [7:0] add_m(input logic [7:0] x);
    return x + m;
  endfunction
  function automatic logic [7:0] rd(input logic [7:0] x);
    return mem[1] + x;
  endfunction
  always @(posedge clk) begin m <= m + 8'd1; a <= a + 8'd2; mem[1] <= mem[1] + 8'd3; end
  a_samp : assert property (@(posedge clk) $sampled(add_m(a)) == 8'(a + m)) else q_samp.push_back($time);
  a_past : assert property (@(posedge clk) m > 1 |-> $past(add_m(a)) == 8'(a + m - 3)) else q_past.push_back($time);
  a_stable : assert property (@(posedge clk) m > 0 |-> !$stable(add_m(a))) else q_stable.push_back($time);
  a_arr : assert property (@(posedge clk) m > 1 |-> $past(rd(a)) == 8'(mem[1] + a - 5)) else q_arr.push_back($time);
  a_plain : assert property (@(posedge clk) add_m(a) == 8'(a + m)) else q_plain.push_back($time);
  task automatic show(input string name, input int q[$]);
    string line;
    line = name;
    foreach (q[i]) line = {line, $sformatf(" %0d", q[i])};
    $display("%s", line);
  endtask
  always #5 clk = ~clk;
  initial begin
    mem[1] = 0;
    repeat (6) @(negedge clk);
    show("samp:", q_samp);
    show("past:", q_past);
    show("stable:", q_stable);
    show("arr:", q_arr);
    show("plain:", q_plain);
    $finish;
  end
endmodule
