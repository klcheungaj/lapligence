// Decision S07-D20: `$` in the index of a queue nested in an element is the
// last index of the queue the element's selection names, and that selection
// is evaluated again for it, after the element's own: `qq[f()][$]` calls `f`
// twice, the first result selects the element and the second the queue whose
// size gives `$`. This holds for reads, writes, `$ - 1`, every container
// level above the queue and each call of a deeper selection.
//
// IEEE 1800-2009 does not say how often the selection is evaluated for `$`.
// 7.10 (SystemVerilog-1800-2009.txt L8977-8978): "Each element in a queue is
// identified by an ordinal number that represents its position within the
// queue, with 0 representing the first, and $ representing the last."
`timescale 1ns/1ns
module tb;
  int qq[$][$];
  int aq[int][$];
  int fq[3][$];
  int q3[$][$][$];
  int n, x;
  function automatic int f();
    n++;
    return n - 1;
  endfunction
  function automatic int g();
    n++;
    return n % 2;
  endfunction
  initial begin
    qq = '{'{1, 2, 3}, '{4, 5}, '{6}};
    aq[0] = '{10, 11, 12}; aq[1] = '{13, 14}; aq[2] = '{15};
    fq[0] = '{20, 21, 22}; fq[1] = '{23, 24}; fq[2] = '{25};
    q3 = '{'{'{1, 2, 3}, '{4, 5}}, '{'{6, 7, 8, 9}, '{10, 11, 12}}};
    n = 0; $display("a %0d %0d", qq[f()][$], n);
    n = 0; $display("b %0d %0d", aq[f()][$], n);
    n = 0; $display("c %0d %0d", fq[f()][$], n);
    n = 0; $display("d %0d %0d", qq[f()][$ - 1], n);
    n = 0; x = qq[f()][$]; $display("e %0d %0d", x, n);
    n = 0; qq[f()][$] = 99; $display("f %p %0d", qq[0], n);
    n = 0; $display("g %0d %0d", q3[g()][g()][$], n);
    n = 0; $display("h %0d %0d", q3[1][f()][$], n);
    n = 0; $display("i %0d %0d", qq[f()].size(), n);
    $finish;
  end
endmodule
