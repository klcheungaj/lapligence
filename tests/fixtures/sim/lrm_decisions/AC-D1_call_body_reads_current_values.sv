// Decision AC-D1: a function called in a concurrent assertion takes its
// actuals' sampled values (a `const ref` actual too), while its body reads
// the current values of the variables it reads when the assertion is
// evaluated (Observed region). In the argument of a sampled value function,
// procedural `$sampled` included, the body reads sampled values too. A
// disable condition and a clock `iff` read current values throughout.
//
// IEEE 1800-2009 16.6 (SystemVerilog-1800-2009.txt L21556-21557): "The
// Boolean expressions used in defining a sequence or property expression
// shall be evaluated over the sampled values of all variables (other than
// local variables as described in 16.10)". 16.9.3 L22669-22670: "The
// $sampled function returns the value of the expression sampled in the
// Preponed region of the simulation time step in which the function is
// called." The text does not say what the body of a called function reads;
// llg follows the industry-standard behaviour, which this case's expected
// output records.
//
// `m`, `mem[1]` and `cr_v` change by nonblocking assignment at each posedge,
// so their sampled and current values differ when the assertions evaluate:
// `a_var` and `a_arr`, whose bodies read `m` and `mem[1]`, fail at every
// clock, while `a_cref` and `a_arg`, which pass the operand as an actual,
// pass. Every 10 ns a process writes `a` and `p` with blocking assignments
// before `$sampled(plus_p(a))`, which therefore returns the old a + old p.
`timescale 1ns/1ps
module tb;
  logic clk = 0;
  logic [7:0] m = 0;
  logic [7:0] mem [0:3];
  logic [7:0] cr_v = 0;
  logic [7:0] a = 0, p = 8'd100, v = 0;
  int f_var = 0, f_arr = 0, f_cref = 0, f_arg = 0;
  function automatic logic [7:0] read_m();
    return m;
  endfunction
  function automatic logic [7:0] read_mem(input int i);
    return mem[i];
  endfunction
  function automatic logic [7:0] read_cref(const ref logic [7:0] x);
    return x;
  endfunction
  function automatic logic [7:0] id(input logic [7:0] x);
    return x;
  endfunction
  function automatic logic [7:0] plus_p(input logic [7:0] x);
    return x + p;
  endfunction
  always @(posedge clk) begin
    m <= m + 8'd1;
    mem[1] <= mem[1] + 8'd1;
    cr_v <= cr_v + 8'd1;
  end
  initial repeat (4) begin
    #10;
    a = a + 8'd1;
    p = p + 8'd1;
    v = $sampled(plus_p(a));
    $display("%0t a=%0d p=%0d v=%0d", $time, a, p, v);
  end
  a_var : assert property (@(posedge clk) read_m() == m) else f_var++;
  a_arr : assert property (@(posedge clk) read_mem(1) == mem[1]) else f_arr++;
  a_cref : assert property (@(posedge clk) read_cref(cr_v) == cr_v) else f_cref++;
  a_arg : assert property (@(posedge clk) id(m) == m) else f_arg++;
  always #5 clk = ~clk;
  initial begin
    mem[1] = 0;
    #42;
    $display("fails var=%0d arr=%0d cref=%0d arg=%0d", f_var, f_arr, f_cref, f_arg);
    $finish;
  end
endmodule
