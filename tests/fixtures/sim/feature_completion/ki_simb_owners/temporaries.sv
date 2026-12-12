`timescale 1ns/1ns
// Plain functions whose temporaries are narrow, wide, few or many, left by
// early returns and named-block disables, and read-only callbacks that
// call them.
module tb;
  logic clk = 0;
  logic [64:0] p;
  logic [64:0] q;
  int passes = 0;

  // One temporary at a time, narrow and wide.
  function automatic logic [7:0] narrow_f(input logic [7:0] x);
    return (x + 8'd3) ^ (x >> 1);
  endfunction

  function automatic logic [199:0] wide_f(input logic [199:0] x);
    return (x + 200'd3) ^ (x >> 1);
  endfunction

  // Many temporaries live at once.
  function automatic logic [64:0] deep(input logic [64:0] a, input logic [64:0] b);
    return (((a + b) * (a - b)) + ((a ^ b) * (a | b))) ^
           (((a & b) + (a * 65'd7)) * ((b - 65'd1) + (a ^ 65'd5)));
  endfunction

  // An early return from inside a loop, in the middle of wide work.
  function automatic logic [99:0] first_set(input logic [99:0] x);
    for (int i = 0; i < 100; i++) begin
      if (x[i]) return (x >> i) + 100'd1;
    end
    return '1;
  endfunction

  // A disabled named block leaves its wide temporaries behind.
  function automatic logic [79:0] until_zero(input logic [79:0] x);
    logic [79:0] acc;
    acc = '0;
    begin : scan
      for (int i = 0; i < 10; i++) begin
        if (x[i*8 +: 8] == 8'd0) disable scan;
        acc = acc + {72'd0, x[i*8 +: 8]};
      end
    end
    return acc;
  endfunction

  always #5 clk = ~clk;

  // A concurrent assertion whose evaluator calls a wide function.
  assert property (@(posedge clk) deep(p, q) == deep(p, q))
    passes++;
  else $display("deep mismatch");

  initial begin
    p = 65'h1_2345_6789_abcd_ef01;
    q = 65'h0_fedc_ba98_7654_3210;
    $display("narrow %h", narrow_f(8'ha5));
    $display("wide %h", wide_f({8{25'h1abcdef}}));
    $display("deep %h", deep(p, q));
    $display("first %h %h", first_set(100'h8000_0000_0000_0000_0000), first_set('0));
    $display("until %h %h", until_zero(80'h0102_0304_0506_0708_090a),
             until_zero(80'h0102_0300_0506_0708_090a));
    repeat (4) @(negedge clk) begin
      p = p * 65'd3 + 65'd1;
      q = q ^ p;
    end
    @(negedge clk);
    $display("passes %0d deep %h", passes, deep(p, q));
    $finish;
  end
endmodule
