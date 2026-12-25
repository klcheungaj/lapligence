// Slices of queues nested in container elements as assignment sources:
// into a queue, a dynamic array, a nested element written whole and a
// concatenation and an `inside` set; bounds with `$` and clipped bounds, a
// selector that calls a function, string, record and three-level elements
// (see the readme).
`timescale 1ns/1ns
module tb;
  typedef struct { int a; string s; } r_t;
  typedef struct { int k; int q[$]; } m_t;
  int qq[$][$];
  int aq[string][$];
  int fq[2][$];
  int q3[$][$][$];
  string sqq[$][$];
  r_t rqq[$][$];
  m_t mq[$];
  int t[$];
  int d[];
  string st[$];
  r_t rt[$];
  int n;
  function automatic int f();
    n++;
    return 0;
  endfunction
  initial begin
    qq = '{'{1, 2, 3, 4}, '{5, 6}};
    aq["x"] = '{7, 8, 9};
    fq[1] = '{10, 11, 12};
    q3 = '{'{'{1}, '{2, 3, 4, 5}}};
    sqq = '{'{"a", "b", "c"}};
    rqq = '{'{'{1, "x"}, '{2, "y"}, '{3, "z"}}};
    mq.push_back('{9, '{4, 5, 6}});
    t = qq[0][1:2]; $display("a %p", t);
    t = qq[1][0:$]; $display("b %p", t);
    t = aq["x"][1:$]; $display("c %p", t);
    t = fq[1][0:1]; $display("d %p", t);
    t = {qq[0][2:3], qq[1][0:0]}; $display("e %p", t);
    t = qq[0][-1:1]; $display("f %p", t);
    t = qq[0][2:9]; $display("g %p %0d", t, t.size());
    n = 0; t = qq[f()][1:2]; $display("i %p %0d", t, n);
    t = q3[0][1][1:2]; $display("j %p", t);
    t = mq[0].q[1:2]; $display("k %p", t);
    st = sqq[0][1:2]; $display("l %p", st);
    rt = rqq[0][0:1]; $display("m %p", rt);
    d = qq[0][1:3]; $display("n %p", d);
    d = t[0:0]; $display("o %p", d);
    aq["y"] = qq[0][1:3]; $display("p %p", aq["y"]);
    qq[1] = qq[0][1:3]; $display("q %p", qq);
    qq[1] = t[1:1]; $display("r %p", qq);
    qq[2] = qq[0][0:1]; $display("s %p", qq);
    $display("t %0d %0d %0d", 3 inside {qq[0][1:2]}, 5 inside {qq[0][1:2]},
             "b" inside {sqq[0][0:1]});
    $finish;
  end
endmodule
