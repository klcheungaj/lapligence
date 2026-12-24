// Queues and dynamic arrays nested in container elements as `ref` and
// `const ref` actuals of tasks and functions. The formal is the element
// itself (13.5.2): changes through another name are seen at once, an
// insertion does not move the reference, and a removed element or a
// reassigned containing queue leaves an outdated reference.
`timescale 1ns/1ns
module tb;
  int qq[$][$];
  int d[string][];
  int aq[int][$];
  logic [64:0] wq[$][$];
  task automatic late(ref int t[$]);
    #1 t.push_back(1);
    $display("late %0d", t.size());
  endtask
  function automatic void add(ref int t[$]);
    t.push_back(2);
  endfunction
  function automatic int cnt(const ref int t[]);
    return t.size();
  endfunction
  task automatic wide(ref logic [64:0] t[$]);
    #1 t.push_back({1'b1, 64'hfedcba9876543210});
  endtask
  task automatic hold(ref int t[$], input string tag);
    $display("%s enter %p", tag, t);
    #1 $display("%s after1 %p", tag, t);
    t.push_back(100);
    #1 $display("%s after2 %p", tag, t);
  endtask
  task automatic watch(const ref int t[$], input string tag);
    wait (t.size() > 1);
    $display("%0t %s watched %p", $time, tag, t);
  endtask
  int n;
  int x[$];
  initial begin
    qq.push_back({});
    late(qq[0]);
    add(qq[0]);
    $display("qq %p", qq);
    d["k"] = new[2];
    n = cnt(d["k"]);
    $display("n %0d", n);
    add(aq[5]);
    late(aq[5]);
    $display("aq %0d %p", aq.num(), aq[5]);
    wq.push_back({});
    wide(wq[0]);
    $display("wq %0d %h", wq[0].size(), wq[0][0]);
    qq = '{'{1}, '{2}};
    fork
      hold(qq[0], "A");
      begin #0; qq[0] = '{7, 8}; end
    join
    $display("A qq %p", qq);
    qq = '{'{1}, '{2}};
    fork
      hold(qq[0], "B");
      begin #0; x = qq.pop_front(); end
    join
    $display("B qq %p x %p", qq, x);
    qq = '{'{1}, '{2}};
    fork
      hold(qq[0], "C");
      begin #0; qq.push_front('{9}); end
    join
    $display("C qq %p", qq);
    qq = '{'{1}, '{2}};
    fork
      hold(qq[0], "D");
      begin #0; qq = '{'{5}, '{6}}; end
    join
    $display("D qq %p", qq);
    aq.delete();
    aq[3] = '{1};
    fork
      hold(aq[3], "E");
      begin #0; aq.delete(3); end
    join
    $display("E aq %0d", aq.num());
    qq = '{'{1}, '{2}};
    fork
      hold(qq[1], "F");
      begin #0; qq[1].push_back(3); end
    join
    $display("F qq %p", qq);
    qq = '{'{1}, '{2}};
    fork
      watch(qq[1], "G");
      #1 qq[1].push_back(4);
    join
    $finish;
  end
endmodule
