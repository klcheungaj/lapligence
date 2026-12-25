`timescale 1ns/1ns
module tb;
  typedef struct { int id; int m[int]; string s[string]; } rec_t;
  typedef struct { int id; int m[2][int]; } rec2_t;
  rec_t rq[$];
  rec_t ra[int];
  rec_t r;
  rec2_t r2q[$];
  rec_t rd[];
  initial begin
    r.id = 1; r.m[2] = 20; r.m[9] = 90; r.s["a"] = "A";
    rq.push_back(r);
    rq[0].m[3] = 30;
    rq[0].s["b"] = "B";
    ra[7] = rq[0];
    ra[7].m.delete(2);
    $display("a %0d %0d %0d %0d %0d", rq[0].m.num(), ra[7].m.num(), rq[0].s.num(), ra[7].s.num(), r.m.num());
    r = ra[7];
    $display("b %0d %0d %s %s", r.m.num(), r.m[9], r.s["a"], r.s["b"]);
    rq.push_front(r);
    $display("c %0d %0d %0d", rq.size(), rq[0] == rq[1], rq[0].m.num());
    r2q.push_back('{1, '{'{4: 40}, '{5: 50}}});
    r2q.push_back(r2q[0]);
    r2q[1].m[1][6] = 60;
    $display("d %0d %0d %0d", r2q[0].m[1].num(), r2q[1].m[1].num(), r2q[1].m[0][4]);
    r2q.push_front(r2q.pop_back());
    $display("e %0d %0d %0d", r2q[0].m[1].num(), r2q[0].m[1][6], r2q.size());
    rd = new[2];
    rd[1] = ra[7];
    rd[0] = rd[1];
    rd[0].s.delete();
    $display("g %0d %0d %0d", rd[0].s.num(), rd[1].s.num(), rd[0].m.num());
    foreach (rq[1].m[k]) $display("h %0d %0d", k, rq[1].m[k]);
    $display("i %p", rq[0].s);
    $display("j %0d %0d %s", rd[1].m.num(), rd[0].s.num(), rd[1].s["a"]);
    $finish;
  end
endmodule
