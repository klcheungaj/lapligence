// Narrow expressions whose operands carry X or Z. With known operands a model
// computes each of these natively on the value words; with an X or Z in any
// operand it computes the same expression with the four-state routines. The
// expected output is the IEEE 1800-2009 result for both (see readme.md).
module tb;
  logic [7:0] a, b;
  logic signed [7:0] sa, sb;
  logic [2:0] n;
  logic c;
  task automatic show(input string what);
    $display("%s: add=%b sub=%b mul=%b", what, a + b, a - b, a * b);
    $display("%s: and=%b or=%b xor=%b xnor=%b", what, a & b, a | b, a ^ b, a ~^ b);
    $display("%s: eq=%b ne=%b ceq=%b cne=%b weq=%b lt=%b ge=%b slt=%b", what,
             a == b, a != b, a === b, a !== b, a ==? b, a < b, a >= b, sa < sb);
    $display("%s: land=%b lor=%b impl=%b eqv=%b lnot=%b", what,
             a && b, a || b, a -> b, a <-> b, !a);
    $display("%s: neg=%b not=%b rand=%b ror=%b rxor=%b rnand=%b rnor=%b rxnor=%b", what,
             -a, ~a, &a, |a, ^a, ~&a, ~|a, ~^a);
    $display("%s: shl=%b shr=%b ashr=%b shlc=%b ashrc=%b", what,
             a << n, a >> n, sa >>> n, a << 2, sa >>> 3);
    $display("%s: mux=%b cat=%b rep=%b part=%b bit=%b idx=%b", what,
             c ? a : b, {a[3:0], b[3:0]}, {2{a[1:0]}}, a[6:2], a[n], a[n +: 3]);
    $display("%s: cast=%b ext=%b sext=%b two=%0d", what, 4'(a), 12'(a), 12'(sa), int'(a));
  endtask
  initial begin
    a = 8'h5a; b = 8'h0f; sa = a; sb = b; n = 3'd2; c = 1'b1;
    show("known");
    b = 8'b0000_x111; sb = b;
    show("x in b");
    b = 8'h0f; sb = b; a = 8'bz101_1010; sa = a;
    show("z in a");
    a = 8'h5a; sa = a; n = 3'b0x0;
    show("x count");
    n = 3'd7;
    show("index past");
    n = 3'd2; c = 1'bx;
    show("x select");
    c = 1'bz; b = 8'h5a; sb = b;
    show("z select, equal arms");
    a = 8'hxx; b = 8'h00; sa = a; sb = b; c = 1'b0;
    show("all x and zero");
    $finish;
  end
endmodule
