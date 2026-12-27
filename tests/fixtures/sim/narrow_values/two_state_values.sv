// Four-state values with X and Z converted to two-state ones: formals and
// results of two-state functions, nested calls, casts, stores to two-state
// variables of 1, 32, 33, 63 and 64 bits, unsigned and signed, and known
// constants. X and Z bits become 0; the expected output is the IEEE
// 1800-2009 result (see readme.md).
module tb;
  logic [31:0] a;
  logic signed [31:0] sa;
  logic [63:0] w;
  logic [32:0] v33;
  logic signed [62:0] v63;
  logic x1;
  bit b1;
  bit [31:0] b32;
  bit signed [32:0] b33;
  bit signed [62:0] b63;
  bit [63:0] b64;
  int i;

  function automatic int twice(input int n);
    return n + n;
  endfunction

  function automatic int low(input int n);
    return n & 32'hff;
  endfunction

  function automatic bit [63:0] pass64(input bit [63:0] n);
    return n;
  endfunction

  initial begin
    a = 32'h0000_00zx;
    sa = 32'shffff_fx0f;
    w = 64'h8000_0000_xxzz_0001;
    v33 = 33'h1_zzzz_0003;
    v63 = 63'sh7xxx_0000_0000_0005;
    x1 = 1'bx;
    $display("calls %0d %0d %0d", twice(a), low(twice(sa)), twice(low(a + 1)));
    $display("casts %0d %h %h", int'(sa), 64'(pass64(w)), pass64(w ^ 64'hff));
    b1 = x1;
    b32 = a | 32'h100;
    b33 = v33;
    b63 = v63;
    b64 = w;
    $display("stores %b %h %h %h %h", b1, b32, b33, b63, b64);
    b1 = 1'b1;
    b32 = 32'd7;
    i = 5;
    b64 = '1;
    $display("known %b %h %0d %h", b1, b32, i, b64);
    i = sa;
    $display("int %0d", i);
    i = twice(i) + twice(5);
    $display("sum %0d", i);
    $finish;
  end
endmodule
