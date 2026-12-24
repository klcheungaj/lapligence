// Decision EO-D4, selectors of arrays nested in container elements: in a
// statement with a call or an assignment operator, a queue, dynamic or
// associative array nested in an element of a queue, dynamic or associative
// array (`aq[k][2]` of `int aq[int][int][$]`) is selected where its use
// starts in the operand order, at every depth, so a call to its left that
// changes `k` selects the element after the call (`x = g() + aq[k][2][0]`
// reads `aq[1][2][0]`): packed, real and string reads, methods, queries and
// `$`, whole reads (`%p`, a container actual, a concatenation item, an
// equality), increments and popping methods, actuals, conditions, a loop
// condition at each evaluation, a returned value, an initializer and an
// element target's value; a nested assignment the statement runs first
// (decision EO-D1) precedes every select, a method's receiver too. A read
// before the effect keeps the element selected first; an element target is
// located after its right-hand side, and the target of an assignment
// operator or a method's receiver before its operands. The same holds for a
// record element of such an array and its queue member, and for a container
// below a fixed level of an element (`v[k][1][0][7]` of
// `int v[int][2][$][int]`).
//
// IEEE 1800-2009 10.4.1 (SystemVerilog-1800-2009.txt L13026-13027): "The
//   order of evaluation of the variable_lvalue and the expression on the
//   right-hand side is undefined if a timing control is not specified."
// IEEE 1800-2009 11.4.2 (L14500): "The ordering of assignment operations
//   relative to any other operation within an expression is undefined."
// IEEE 1800-2009 13.5 (L19070): "The order of evaluation of the expressions
//   in the argument list is undefined."
module tb;
  typedef struct { int q[$]; int v; } r_t;
  int aq[int][int][$];
  int a4[int][int][int][$];
  int sq[string][int][$];
  int qa[$][int][$];
  r_t raq[int][int][$];
  int v[int][2][$][int];
  string ss[int][int][$];
  real rr[int][int][$];
  int t[$];
  int x, k;
  real r;
  string s, s2;
  bit c = 1;
  function automatic int g();
    k = 1;
    s = "b";
    return 1;
  endfunction
  function automatic string gs();
    k = 1;
    return "<";
  endfunction
  function automatic int two(int a, int b);
    return a * 100 + b;
  endfunction
  function automatic int tot(int a, int b[$]);
    return a * 100 + b.sum();
  endfunction
  function automatic int f();
    return g() + aq[k][2][0];
  endfunction
  task automatic tref(input int b, ref int a[$]);
    a.push_back(b);
  endtask
  task automatic reset();
    k = 5;
    s = "a";
    x = 0;
    t.delete();
    aq.delete();
    aq[5][2] = '{50, 51};
    aq[1][2] = '{10, 11};
    aq[5][3] = '{70};
    aq[1][3] = '{30};
    a4.delete();
    a4[5][1][2] = '{500};
    a4[1][1][2] = '{100};
    a4[1][5][2] = '{900};
    sq.delete();
    sq["a"][2] = '{60};
    sq["b"][2] = '{20};
    qa.delete();
    for (int i = 0; i < 6; i++) begin
      int e[int][$];
      e[2] = '{i * 10};
      qa.push_back(e);
    end
    raq.delete();
    begin
      r_t e;
      e.v = 50;
      e.q = '{1, 2, 3};
      raq[5][2].push_back(e);
      e.v = 10;
      e.q = '{4};
      raq[1][2].push_back(e);
    end
    v.delete();
    begin
      int e[int];
      e[7] = 57;
      v[5][1].push_back(e);
      e[7] = 17;
      v[1][1].push_back(e);
    end
    ss.delete();
    ss[5][2] = '{"x"};
    ss[1][2] = '{"y"};
    rr.delete();
    rr[5][2] = '{5.5};
    rr[1][2] = '{1.5};
  endtask
  task automatic show(string tag);
    $display("%s k=%0d x=%0d %p %p", tag, k, x, aq[5][2], aq[1][2]);
  endtask
  initial begin
    reset(); x = g() + aq[k][2][0]; show("after");
    reset(); x = aq[k][2][0] + g(); show("before");
    reset(); x = aq[k][2][0] + g() + aq[k][2][1]; show("around");
    reset(); x = g() + aq[k][2][0] + aq[k][3][0]; show("twice");
    reset(); x = g() + aq[k][2].sum() + aq[k][2][$]; show("methods");
    reset(); x = g() + aq[k][2].sum() with (item * 2); show("with");
    reset(); x = g() + aq[k][2].pop_front(); show("pop");
    reset(); x = g() + aq[k][2][0]++; show("increment");
    reset(); x = (k = 1) + aq[k][2][0]; show("nested");
    reset(); aq[k][2].push_back((k = 1)); show("receiver nested");
    reset(); aq[k][2].push_back(g()); show("receiver");
    reset(); aq[k][2][0] = g() + aq[k][2][1]; show("target");
    reset(); aq[k][2][0] += g(); show("compound");
    reset(); x = two(g(), aq[k][2][0]); show("actual");
    reset(); x = tot(g(), aq[k][2]); show("container actual");
    reset(); tref(g(), aq[k][2]); show("ref actual");
    reset(); t = {g(), aq[k][2]}; x = t.size(); show("concat");
    reset(); t = '{10, 11}; x = g() + (aq[k][2] == t); show("equality");
    reset(); $display("display %0d %0d %p", g(), aq[k][2][0], aq[k][3]);
    reset(); if (g() + aq[k][2][0] == 11) x = 1; else x = 2; show("if");
    reset(); case (g() + aq[k][2][0]) 11: x = 1; default: x = 2; endcase show("case");
    reset(); while (g() + aq[k][2][0] < 12) begin x++; aq[1][2][0]++; end show("while");
    reset(); x = f(); show("return");
    reset(); begin automatic int z = g() + aq[k][2][0]; x = z; end show("initializer");
    reset(); x = (g() > 0) ? aq[k][2][0] : 0; show("conditional");
    reset(); x = c && (g() + aq[k][2][0] == 11); show("lazy");
    reset(); x = g() + a4[k][1][2][0] + a4[1][k][2][0]; show("depth four");
    reset(); x = g() + sq[s][2][0]; show("string key");
    reset(); x = g() + qa[k][2][0]; show("queue level");
    reset(); x = g() + raq[k][2][0].v * 10 + raq[k][2][0].q.size(); show("record");
    reset(); x = g() + v[k][1][0][7]; show("fixed level");
    reset(); s2 = {gs(), ss[k][2][0]}; $display("string %s", s2);
    reset(); r = g() + rr[k][2][0]; $display("real %0.1f", r);
    $finish(0);
  end
endmodule
