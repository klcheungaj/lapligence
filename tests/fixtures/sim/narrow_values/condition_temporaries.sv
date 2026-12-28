// Conditions on values a model first copies into temporaries: cells of
// arrays read in the bodies of a generate loop, results of narrow operators
// that a short circuit tests, conditional operators whose condition holds
// X, ports bound to parts of a resolved net passed to functions, and sampled
// values in a concurrent assertion; the cells, ports and sampled values
// hold 0, 1, X and Z. The expected output is the IEEE 1800-2009 result (see
// readme.md).
`timescale 1ns / 1ns

module leaf (
    inout wire [3:0] p,
    input logic en,
    input logic [3:0] d,
    output int ones,
    output logic floating
);
  function automatic int count_ones(input logic [3:0] x);
    return $countones(x);
  endfunction
  function automatic logic all_z(input logic [3:0] x);
    return x === 4'bzzzz;
  endfunction
  assign p = en ? d : 4'bz;
  always_comb begin
    ones = count_ones(p);
    floating = all_z(p) || count_ones(p) > 2;
  end
endmodule

module tb;
  logic clk = 1'b0;
  logic flags[4];
  logic [2:0] nib[4];
  logic a, c;
  logic [1:0] s;
  logic [3:0] pick;
  int calls;
  wire [7:0] bus;
  logic en0, en1;
  logic [3:0] d0, d1;
  int o0, o1;
  logic f0, f1;

  function automatic logic [3:0] tag(input logic [3:0] value);
    calls = calls + 1;
    return value;
  endfunction

  leaf u0 (.p(bus[5:2]), .en(en0), .d(d0), .ones(o0), .floating(f0));
  leaf u1 (.p(bus[3:0]), .en(en1), .d(d1), .ones(o1), .floating(f1));

  logic [2:0] seen[4];

  for (genvar g = 0; g < 4; g++) begin : lane
    always @(posedge clk) begin
      seen[g] = 3'b000;
      if (flags[g]) seen[g][0] = 1'b1;
      if (!nib[g][0] && (nib[g] > 3'd1)) seen[g][1] = 1'b1;
      if (flags[g] || nib[g][2]) seen[g][2] = 1'b1;
    end
  end

  always @(posedge clk) pick = s[0] ? tag(4'h1) : s[1] ? tag(4'h2) : tag(4'h3);

  always @(negedge clk) if ($time != 0) begin
    $display("%0t seen=%b %b %b %b pick=%b calls=%0d", $time, seen[0], seen[1], seen[2], seen[3],
             pick, calls);
    $display("%0t bus=%b u0: %0d %b u1: %0d %b", $time, bus, o0, f0, o1, f1);
  end

  assert property (@(posedge clk) a |-> c && $stable(s))
  else $display("%0t assertion failed", $time);

  initial begin
    calls = 0;
    a = 1'b0;
    c = 1'b0;
    s = 2'b00;
    en0 = 1'b0;
    en1 = 1'b0;
    d0 = 4'b1011;
    d1 = 4'b0110;
    flags[0] = 1'b0;
    flags[1] = 1'b1;
    flags[2] = 1'bx;
    flags[3] = 1'bz;
    nib[0] = 3'b110;
    nib[1] = 3'b011;
    nib[2] = 3'b1x0;
    nib[3] = 3'bz10;
    #5 clk = 1'b1;
    #5 clk = 1'b0;
    a = 1'b1;
    c = 1'b1;
    s = 2'bx1;
    en0 = 1'b1;
    flags[0] = 1'b1;
    nib[3] = 3'b100;
    #5 clk = 1'b1;
    #5 clk = 1'b0;
    c = 1'bx;
    s = 2'b1x;
    en1 = 1'b1;
    flags[2] = 1'b0;
    nib[2] = 3'bx01;
    #5 clk = 1'b1;
    #5 clk = 1'b0;
    a = 1'bx;
    c = 1'b1;
    s = 2'b10;
    en0 = 1'b0;
    #5 clk = 1'b1;
    #5 clk = 1'b0;
    a = 1'b1;
    #5 clk = 1'b1;
    #5 clk = 1'b0;
    #1 $finish;
  end
endmodule
