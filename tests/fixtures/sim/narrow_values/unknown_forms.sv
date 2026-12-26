// Narrow expressions with X and Z operands at the widths next to the word
// boundaries, unsigned and signed, in every place a value goes: a printed
// temporary, a condition, a blocking store (also to a two-state variable), a
// combinational store, a nonblocking store and a function's local. With an X
// or Z in any operand a model computes them from both planes of the operands
// or with the four-state routines; the expected output is the IEEE 1800-2009
// result either way (see readme.md).
module forms #(parameter int W = 8);
  logic clk = 1'b0;
  logic [W-1:0] a, b;
  logic signed [W-1:0] sa, sb;
  logic [7:0] n;
  logic signed [7:0] s8;
  logic c;
  logic [99:0] wv;
  logic [W-1:0] y_mix, y_or, q_and, q_mux, r;
  logic y_eq, q_lt;
  bit [W-1:0] t_add, t_xor;
  logic [7:0] m8;

  function automatic logic [W-1:0] mix(input logic [W-1:0] x, input logic [W-1:0] z);
    logic [W-1:0] t;
    t = (x & z) | (x ^ ~z);
    return t;
  endfunction

  always_comb y_mix = mix(a, b);
  always_comb y_or = a | b;
  always_comb y_eq = a == b;
  always_comb t_add = a + b;
  always @(posedge clk) begin
    q_and <= a & sb;
    q_mux <= c ? a : b;
    q_lt <= sa < sb;
  end

  task automatic set(input int k);
    a = W'(64'hf0e1_d2c3_b4a5_9687);
    b = W'(64'h0123_4567_89ab_cdef);
    n = 8'd3;
    s8 = -8'sd5;
    c = 1'b1;
    wv = {100{1'b1}} ^ (100'h5 << 37);
    case (k)
      1: begin
        a[0] = 1'bx;
        b[W-1] = 1'bz;
        c = 1'bx;
        n = 8'b0000_0x01;
        s8 = 8'sb1x00_0011;
        wv[30 + W / 2] = 1'bx;
      end
      2: begin
        a = '0;
        b[W / 2] = 1'bx;
        c = 1'bz;
        n = 8'(W - 1);
      end
      3: begin
        a = 'x;
        b = '0;
        c = 1'b0;
        n = 8'(W + 2);
        wv = 'z;
      end
      default: ;
    endcase
    sa = a;
    sb = b;
    m8 = 8'(b);
    if (k == 2) sa[W-1] = 1'bx;
    if (k == 3) sb = 'z;
  endtask

  task automatic run(input int k);
    set(k);
    $display("w%0d k%0d add=%b sub=%b mul=%b neg=%b sadd=%b umix=%b smul=%b", W, k,
             a + b, a - b, a * b, -a, sa + s8, a + s8, sa * sb);
    $display("w%0d k%0d and=%b or=%b xor=%b xnor=%b not=%b sand=%b", W, k,
             a & b, a | b, a ^ b, a ~^ b, ~a, sa & s8);
    $display("w%0d k%0d rand=%b ror=%b rxor=%b rnand=%b rnor=%b rxnor=%b lnot=%b", W, k,
             &a, |a, ^a, ~&b, ~|b, ~^b, !b);
    $display("w%0d k%0d eq=%b ne=%b ceq=%b cne=%b weq=%b wne=%b seq=%b", W, k,
             a == b, a != b, a === b, a !== b, a ==? b, a !=? b, sa == s8);
    $display("w%0d k%0d lt=%b le=%b gt=%b ge=%b slt=%b sge=%b ult=%b", W, k,
             a < b, a <= b, a > b, a >= b, sa < sb, sa >= s8, a < s8);
    $display("w%0d k%0d land=%b lor=%b impl=%b eqv=%b", W, k,
             a && b, a || c, c -> b, a <-> c);
    $display("w%0d k%0d shl=%b shr=%b ashr=%b ashr_top=%b ashl=%b shl_out=%b", W, k,
             a << 1, b >> (W / 2), sa >>> 1, sa >>> (W - 1), sb <<< 2, a << W);
    $display("w%0d k%0d mux=%b smux=%b fmux=%b", W, k,
             c ? a : b, c ? sa : s8, c ? a : '1);
    $display("w%0d k%0d cat=%b rep=%b ends=%b part=%b wpart=%b", W, k,
             {a[0], n, b[0]}, {3{n[2:0]}}, {a[W-1], b[0]}, a[W-1:W/2], wv[W+29:30]);
    $display("w%0d k%0d cast=%b scast=%b ncast=%b s8cast=%b u=%b s=%b two=%b", W, k,
             16'(a), 16'(sa), W'(n), W'(s8), $unsigned(sa), $signed(a), int'(sa));
    $display("w%0d k%0d vshl=%b vshr=%b vashr=%b bit=%b wbit=%b idx=%b nidx=%b widx=%b", W, k,
             a << n, b >> n, sa >>> n, a[n], wv[n], m8[n +: 2], m8[n -: 2], wv[n +: 3]);
    if (a + b) $display("w%0d k%0d if-sum true", W, k);
    else $display("w%0d k%0d if-sum false", W, k);
    if ((a | b) == b) $display("w%0d k%0d if-eq true", W, k);
    else $display("w%0d k%0d if-eq false", W, k);
    r = (a ^ b) + sb;
    t_xor = a ^ b;
    #1;
    $display("w%0d k%0d r=%b t_xor=%b y_mix=%b y_or=%b y_eq=%b t_add=%b", W, k,
             r, t_xor, y_mix, y_or, y_eq, t_add);
    clk = 1'b1;
    #1;
    $display("w%0d k%0d q_and=%b q_mux=%b q_lt=%b", W, k, q_and, q_mux, q_lt);
    clk = 1'b0;
  endtask
endmodule

module tb;
  forms #(.W(1)) w1();
  forms #(.W(32)) w32();
  forms #(.W(33)) w33();
  forms #(.W(63)) w63();
  forms #(.W(64)) w64();
  initial begin
    for (int k = 0; k < 4; k++) begin
      w1.run(k);
      w32.run(k);
      w33.run(k);
      w63.run(k);
      w64.run(k);
    end
    $finish;
  end
endmodule
