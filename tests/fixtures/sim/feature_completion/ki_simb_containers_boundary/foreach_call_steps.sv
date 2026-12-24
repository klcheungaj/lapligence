// `foreach` over an array selected through a call, a computed handle or a
// selection that calls a function: the selection is evaluated at each bound
// test and at each key step, at every level (decision S12-D1; IEEE
// 1800-2009 12.7.3 does not say). The counts are those an
// industry-standard simulator prints.
`timescale 1ns/1ns
module tb;
  class C;
    int m[string];
    int aq[int][$];
    int qq[$][$];
    int aa[int][int];
  endclass
  C h, list[$];
  int aa[int][int];
  int aq[int][$];
  int calls;
  function automatic C get();
    calls++;
    return h;
  endfunction
  function automatic int f();
    calls++;
    return 2;
  endfunction
  initial begin
    h = new;
    h.m["a"] = 1;
    h.m["b"] = 2;
    h.aq[1] = '{10, 11};
    h.aq[2] = '{20};
    h.qq = '{'{1, 2}, '{3}};
    h.aa[1][4] = 14;
    h.aa[1][5] = 15;
    h.aa[3][6] = 36;
    list.push_back(h);
    aa[2][8] = 28;
    aa[2][9] = 29;
    aq[2] = '{5, 6, 7};
    calls = 0; foreach (get().m[k]) $display("a %s", k); $display("a calls %0d", calls);
    calls = 0; foreach (get().aq[k]) $display("b %0d", k); $display("b calls %0d", calls);
    calls = 0; foreach (get().aq[k, i]) $display("c %0d %0d", k, i); $display("c calls %0d", calls);
    calls = 0; foreach (get().qq[i, j]) $display("d %0d %0d", i, j); $display("d calls %0d", calls);
    calls = 0; foreach (get().aa[k, j]) $display("e %0d %0d", k, j); $display("e calls %0d", calls);
    calls = 0; foreach (aa[f()][k]) $display("f %0d", k); $display("f calls %0d", calls);
    calls = 0; foreach (aq[f()][i]) $display("g %0d %0d", i, aq[2][i]); $display("g calls %0d", calls);
    foreach (list[0].aa[k, j]) $display("i %0d %0d %0d", k, j, list[0].aa[k][j]);
    $finish;
  end
endmodule
