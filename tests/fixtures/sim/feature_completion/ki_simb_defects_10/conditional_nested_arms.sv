// Alternatives of a conditional operator of queue type that name a queue
// nested in a container element whole: an alternative is evaluated only
// when its predicate selects it, and both when the predicate is unknown;
// also as an item of a set (`inside`).
module tb;
  typedef int q_t[$];
  typedef struct { int q[$]; int v; } r_t;
  int qq[int][$];
  int dq[$][$];
  int aq[int][int][$];
  int sq[string][$];
  r_t rq[$];
  int t[$];
  int x, k, calls;
  bit c;
  logic cx;
  function automatic bit setk();
    k = 1;
    return 1;
  endfunction
  function automatic int pick5();
    calls++;
    return 5;
  endfunction
  function automatic int total(int a[$]);
    return a.sum();
  endfunction
  function automatic q_t choose(bit b);
    return b ? qq[5] : dq[0];
  endfunction
  function automatic int inner(bit b);
    int r[$];
    r = b ? dq[1] : qq[5];
    return r.size();
  endfunction
  task automatic reset();
    r_t e;
    qq.delete();
    qq[5] = '{1, 2, 3};
    dq.delete();
    dq.push_back('{4, 5});
    dq.push_back('{6});
    aq.delete();
    aq[1][2] = '{10, 11};
    aq[5][2] = '{50};
    sq.delete();
    sq["a"] = '{7, 8};
    rq.delete();
    e.q = '{20, 21};
    e.v = 2;
    rq.push_back(e);
    t = '{9};
    k = 5;
    calls = 0;
    c = 1;
    cx = 1'bx;
  endtask
  initial begin
    reset(); t = c ? qq[5] : t; $display("a %p", t);
    reset(); c = 0; t = c ? t : qq[5]; $display("b %p", t);
    reset(); t = c ? dq[0] : dq[1]; $display("c %p", t);
    reset(); c = 0; t = c ? dq[0] : dq[1]; $display("d %p", t);
    reset(); t = c ? aq[k][2] : t; $display("e %p", t);
    reset(); t = setk() ? aq[k][2] : t; $display("f %p", t);
    reset(); t = c ? (k == 5 ? qq[5] : dq[0]) : t; $display("g %p", t);
    reset(); t = cx ? qq[5] : dq[0]; $display("h %p", t);
    reset(); t = cx ? dq[1] : qq[k + 1]; $display("i %p", t);
    reset(); dq[0] = c ? dq[1] : dq[0]; $display("j %p", dq);
    reset(); dq[1] = c ? qq[5] : t; $display("k %p", dq);
    reset(); c = 0; t = c ? qq[pick5()] : t; $display("l %p %0d", t, calls);
    reset(); t = c ? qq[pick5()] : t; $display("m %p %0d", t, calls);
    reset(); t = c ? qq[7] : t; $display("n %p %0d", t, qq.num());
    reset(); x = total(c ? qq[5] : t); $display("o %0d", x);
    reset(); t = choose(0); $display("p %p", t);
    reset(); x = inner(1); $display("q %0d", x);
    reset(); t = c ? sq["a"] : t; $display("r %p", t);
    reset(); t = c ? rq[0].q : t; $display("s %p", t);
    reset(); for (int i = 0; i < 2; i++) begin t = i ? dq[i] : qq[5]; $display("t %0d %p", i, t); end
    reset(); $display("u %0d %0d %0d", 5 inside {c ? dq[0] : t}, 6 inside {!c ? dq[0] : dq[1]}, 9 inside {c ? qq[5] : t});
    $finish;
  end
endmodule
