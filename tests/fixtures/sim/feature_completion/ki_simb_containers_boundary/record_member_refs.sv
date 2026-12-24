// Queue and dynamic-array members of record elements of queues,
// associative and fixed arrays as `ref` and `const ref` actuals (13.5.2:
// a member of an unpacked structure or an element of an unpacked array):
// the formal is the member itself, also while a task waits.
`timescale 1ns/1ns
module tb;
  typedef struct { int a; int q[$]; int d[]; } rec_t;
  rec_t rq[$];
  rec_t ra[string];
  rec_t rf[2];
  task automatic late(ref int t[$], input string tag);
    $display("%0t %s enter %p", $time, tag, t);
    #1 t.push_back(1);
    $display("%0t %s late %0d", $time, tag, t.size());
  endtask
  function automatic void add(ref int t[$]);
    t.push_back(2);
  endfunction
  function automatic int cnt(const ref int t[]);
    return t.size();
  endfunction
  task automatic watch(const ref int t[$], input string tag);
    wait (t.size() > 3);
    $display("%0t %s watched %p", $time, tag, t);
  endtask
  int n;
  rec_t r;
  initial begin
    r.a = 1;
    r.q = '{7};
    rq.push_back(r);
    add(rq[0].q);
    late(rq[0].q, "A");
    rq[0].d = new[3];
    n = cnt(rq[0].d);
    $display("rq %0d %p %0d", rq[0].a, rq[0].q, n);
    r.a = 2;
    r.q.delete();
    ra["k"] = r;
    fork
      late(ra["k"].q, "B");
      #0 ra["k"].q.push_back(9);
    join
    add(ra["k"].q);
    $display("ra %p", ra["k"].q);
    rf[0].a = 3;
    add(rf[1].q);
    late(rf[1].q, "C");
    $display("rf %0d %p %p", rf[0].a, rf[0].q, rf[1].q);
    fork
      watch(rq[0].q, "D");
      #2 rq[0].q.push_back(4);
    join
    $finish;
  end
endmodule
