// Decision SB-D7: a bounded queue nested in a container element keeps only
// the elements within its bound after every write, as a bounded queue
// variable does: an unbounded function result or variable assigned whole to
// `int rbd[$][$:1]`, a queue assigned to or pushed as one of its elements,
// a push onto a full nested queue and an assignment pattern each discard the
// elements beyond index 1. The expected output follows the clause; the
// industry-standard simulator keeps the out-of-bounds elements of nested
// bounded queues, which the clause forbids, and llg departs from it.
//
// IEEE 1800-2009 7.10.5 (SystemVerilog-1800-2009.txt L9214-9217):
//   "A bounded queue shall not have an element whose index is higher than
//   the queue's declared upper bound. Operations on bounded queues shall
//   behave exactly as if the queue were unbounded except that if, after any
//   operation that writes to a bounded queue variable, that variable has any
//   elements beyond its bound, then all such out-of-bounds elements shall be
//   discarded and a warning shall be issued."
module tb;
  typedef int u_t[$][$];
  int rbd[$][$:1];
  int ub[$][$];
  int q3[$];
  function automatic u_t mku();
    return '{'{1, 2, 3}, '{4}};
  endfunction
  initial begin
    rbd = mku();
    $display("a %p %0d", rbd, rbd[0].size());
    ub = '{'{5, 6, 7}, '{8, 9, 10}};
    rbd = ub;
    $display("b %p", rbd);
    q3 = '{11, 12, 13};
    rbd[1] = q3;
    $display("c %p", rbd);
    rbd.push_back(q3);
    $display("d %p", rbd);
    rbd[0].push_back(14);
    $display("e %p", rbd);
    rbd = '{'{1, 2, 3}};
    $display("f %p", rbd);
    $finish;
  end
endmodule
