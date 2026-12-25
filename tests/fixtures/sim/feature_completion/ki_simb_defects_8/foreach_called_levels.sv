// `foreach` over an element selected by a call: the selection is evaluated
// again at each bound test and key step of every level, keyed or indexed,
// as the trusted commercial simulator does (decision S12-D1; see the
// readme). The counts follow the traversal: each `first`, `next` and size
// test of a level evaluates `f()` once.
`timescale 1ns/1ns
module tb;
  class C;
    int a3[int][int][int];
  endclass
  C h;
  int a3[int][int][int];
  int aqa[int][$][int];
  int aaq[int][int][$];
  int a4[int][int][int][int];
  int sa[string][int][int];
  int sq[string][int];
  int calls, sum;
  function automatic int f();
    calls++;
    return 2;
  endfunction
  function automatic string s();
    calls++;
    return "x";
  endfunction
  function automatic C get();
    calls++;
    return h;
  endfunction
  initial begin
    h = new;
    a3[2][1][4] = 14; a3[2][1][5] = 15; a3[2][3][6] = 36;
    h.a3 = a3;
    aqa[2] = '{a3[2][1], a3[2][3]};
    aaq[2][1] = '{7, 8}; aaq[2][3] = '{9};
    a4[2][1][1][4] = 1; a4[2][1][2][5] = 2; a4[2][3][3][6] = 3;
    sa["x"][1][4] = 14; sa["x"][3][6] = 36;
    sq["x"][1] = 1; sq["x"][3] = 3;
    calls = 0; foreach (a3[f()][k, j]) $display("a %0d %0d", k, j); $display("a calls %0d", calls);
    calls = 0; foreach (aqa[f()][i, k]) $display("b %0d %0d", i, k); $display("b calls %0d", calls);
    calls = 0; foreach (aaq[f()][k, i]) $display("c %0d %0d", k, i); $display("c calls %0d", calls);
    calls = 0; foreach (a4[f()][k, j, m]) $display("d %0d %0d %0d", k, j, m); $display("d calls %0d", calls);
    calls = 0; foreach (a3[f()][k]) $display("e %0d", k); $display("e calls %0d", calls);
    calls = 0; foreach (get().a3[k, j, m]) $display("f %0d %0d %0d", k, j, m); $display("f calls %0d", calls);
    calls = 0; foreach (sa[s()][k, j]) $display("g %0d %0d", k, j); $display("g calls %0d", calls);
    calls = 0; foreach (sq[s()][k]) $display("j %0d", k); $display("j calls %0d", calls);
    calls = 0; sum = 0;
    foreach (aaq[f()][k, i]) begin
      sum += aaq[2][k][i];
      if (k == 1 && i == 0) aaq[2][1].push_back(10);
    end
    $display("k %0d %0d %0d", sum, aaq[2][1].size(), calls);
    calls = 0; sum = 0;
    foreach (a3[f()][k, j]) begin
      sum += a3[2][k][j];
      if (k == 1) a3[2][1].delete(5);
    end
    $display("l %0d %0d %0d", sum, a3[2][1].num(), calls);
    $finish;
  end
endmodule
