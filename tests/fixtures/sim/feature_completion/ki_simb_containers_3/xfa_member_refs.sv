`timescale 1ns/1ns
module tb;
  typedef struct { int id; int m[int]; string s[string]; int q[$]; } rec_t;
  rec_t rq[$];
  rec_t ra[string];
  rec_t r;
  task automatic bump(ref rec_t x);
    x.id++;
    x.m[7] = x.m.num();
    x.s["t"] = "tee";
    x.q.push_back(5);
  endtask
  task automatic watch(ref rec_t x, input string tag);
    #1 $display("%s seen %0d %0d %s %0d", tag, x.m.num(), x.m[9], x.s["w"], x.m[42]);
    x.m.delete(9);
    x.s.delete();
    #1 $display("%s after %0d", tag, x.m.num());
  endtask
  function automatic int peek(const ref rec_t x);
    return x.m.num() * 100 + x.s.num() * 10 + x.q.size();
  endfunction
  initial begin
    r.id = 1;
    r.m = '{1: 11, default: -1};
    r.s["a"] = "ay";
    rq.push_back(r);
    ra["a"] = r;
    bump(rq[0]);
    bump(ra["a"]);
    $display("a %0d %0d %0d %s %0d %0d", rq[0].id, rq[0].m.num(), rq[0].m[7], rq[0].s["t"], rq[0].q.size(), rq[0].m[3]);
    $display("b %0d %0d %0d %s %0d %0d", ra["a"].id, ra["a"].m.num(), ra["a"].m[7], ra["a"].s["t"], ra["a"].q.size(), ra["a"].m[3]);
    $display("c %0d %0d", peek(rq[0]), peek(ra["a"]));
    fork
      watch(rq[0], "q");
      watch(ra["a"], "s");
    join_none
    #0;
    rq[0].m[9] = 99;
    rq[0].s["w"] = "dub";
    ra["a"].m[9] = 98;
    ra["a"].s["w"] = "dee";
    #1.5 $display("d %0d %0d %0d %0d %0d", rq[0].m.num(), rq[0].s.num(), ra["a"].m.num(), ra["a"].s.num(), rq[0].m[9]);
    #1 $finish;
  end
endmodule
