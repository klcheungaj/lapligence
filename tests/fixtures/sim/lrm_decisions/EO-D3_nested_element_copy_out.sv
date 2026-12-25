// Decision EO-D3, output and inout actuals below arrays nested in container
// elements: a packed, real or string element of a queue, dynamic or
// associative array nested in an element of such an array, at any depth
// (`dq[k][0]` of `int dq[$][$]`, `aq[k][2][0]` of `int aq[int][int][$]`,
// `sk[key][0]` of `int sk[string][$]`), passed to an output or inout formal
// is located when the formal is copied out, at every level, as an
// assignment to it would be: a callee that changes `k` moves the copy-out
// (`aq[2][2][0]`), a missing associative entry is created, a position at the
// size of a nested queue appends, and an element removed or shifted by the
// callee is written at the index the actual names then. An inout is copied
// in from the element the actual names when the call starts, after an
// earlier input actual with an effect. This holds for tasks, functions
// called as statements or in expressions, and a task that waits.
//
// IEEE 1800-2009 13.5 (SystemVerilog-1800-2009.txt L19077-19078): "Execution
//   of the return from the subroutine shall pass values from the output and
//   inout type arguments to the corresponding variables in the subroutine
//   call."
// IEEE 1800-2009 13.5.2 (L19185-19187): "an inout argument is copied twice:
//   once from the actual into the argument when the subroutine is called and
//   once from the argument into the actual when the subroutine returns."
`timescale 1ns/1ns
module tb;
  int dq[$][$];
  int qq[int][$];
  int aq[int][int][$];
  int qa[$][int];
  int sk[string][$];
  int a4[int][int][int][$];
  real rq[$][$];
  string ss[int][int][$];
  int k, n, x;
  string key;
  task automatic put(output int o);
    o = 7;
  endtask
  task automatic inc(inout int o);
    o = o + 1;
  endtask
  task automatic move(output int o);
    k = 2;
    key = "b";
    o = 9;
  endtask
  task automatic move_inc(inout int o);
    k = 2;
    o = o + 100;
  endtask
  task automatic shrink(output int o);
    void'(dq[1].pop_back());
    void'(qq[1].pop_back());
    o = 6;
  endtask
  task automatic grow(inout int o);
    dq[1].push_front(8);
    o = o + 1;
  endtask
  task automatic later(output int o);
    #1 k = 0;
    o = 3;
  endtask
  task automatic both(output int a, output int b);
    k = 0;
    a = 1;
    b = 2;
  endtask
  task automatic after_bump(input int a, inout int b);
    b = b + a;
  endtask
  task automatic put_real(output real o);
    k = 0;
    o = 2.5;
  endtask
  task automatic put_string(inout string o);
    k = 0;
    o = {o, "!"};
  endtask
  function automatic int fout(output int o);
    k = 0;
    o = 11;
    return 1;
  endfunction
  function automatic int bump();
    k = 0;
    return 5;
  endfunction
  task automatic reset();
    dq.delete();
    dq.push_back('{0, 5});
    dq.push_back('{1, 2});
    dq.push_back('{0, 0});
    qq.delete();
    qq[1] = '{0, 5};
    qq[2] = '{0, 0};
    aq.delete();
    aq[1][2] = '{0, 5};
    aq[2][2] = '{0, 0};
    qa.delete();
    qa.push_back('{1:0});
    qa.push_back('{1:5});
    qa.push_back('{1:0});
    sk.delete();
    sk["a"] = '{1};
    sk["b"] = '{2};
    a4.delete();
    a4[1][1][2] = '{1};
    a4[2][1][2] = '{2};
    rq.delete();
    rq.push_back('{1.0});
    rq.push_back('{2.0});
    ss.delete();
    ss[0][2] = '{"p"};
    ss[1][2] = '{"q"};
    k = 1;
    key = "a";
  endtask
  initial begin
    reset(); put(dq[k][0]); inc(dq[k - 1][1]); $display("a %p", dq);
    reset(); put(qq[k][0]); inc(qq[k][1]); $display("b %p", qq[1]);
    reset(); put(aq[k][2][0]); inc(aq[k][2][1]); $display("c %p", aq[1][2]);
    reset(); move(dq[k][0]); $display("d %p", dq);
    reset(); move(qq[k][0]); $display("e %p %p", qq[1], qq[2]);
    reset(); move(aq[k][2][0]); $display("f %p %p", aq[1][2], aq[2][2]);
    reset(); move(qa[k][1]); $display("g %0d %0d", qa[1][1], qa[2][1]);
    reset(); move(sk[key][0]); $display("h %p %p", sk["a"], sk["b"]);
    reset(); move(a4[k][1][2][0]); $display("i %p %p", a4[1][1][2], a4[2][1][2]);
    reset(); move_inc(dq[k][1]); $display("j %p", dq);
    reset(); move_inc(aq[k][2][1]); $display("k %p %p", aq[1][2], aq[2][2]);
    reset(); shrink(dq[k][1]); $display("l %p", dq);
    reset(); shrink(qq[k][1]); $display("m %p", qq[1]);
    reset(); grow(dq[k][0]); $display("n %p", dq);
    reset(); later(dq[k][0]); $display("o %p", dq);
    reset(); both(dq[k][0], dq[k][1]); $display("p %p", dq);
    reset(); move(qq[k + 5][0]); $display("q %0d %p", qq.num(), qq[7]);
    reset(); move(dq[k][2]); $display("r %p", dq);
    reset(); put(dq[k][$]); $display("s %p", dq);
    reset(); after_bump(bump(), dq[k][1]); $display("t %p", dq);
    reset(); void'(fout(dq[k][0])); $display("u %p", dq);
    reset(); put_real(rq[k][0]); $display("v %p", rq);
    reset(); put_string(ss[k][2][0]); $display("w %p %p", ss[0][2], ss[1][2]);
    reset(); x = fout(aq[k][2][0]) + 1; $display("x %0d %p %p", x, aq[1][2], aq[2][2]);
    reset();
    fork
      begin wait (dq[2][0] == 7); $display("y %0t", $time); end
      begin wait (aq[2][2][0] == 9); $display("z %0t", $time); end
    join_none
    #1 put(dq[2][0]);
    #1 move(aq[k][2][0]);
    #1 $finish;
  end
endmodule
