// Nonblocking assignments of whole member arrays of 16 or more cells that a
// static subroutine record holds in one item, and of whole cells of them,
// while the cells hold queue, associative and string members: the source is
// taken when the assignment executes, the target written when the update
// commits, after same-step blocking writes (SV 10.4.2, 4.9.4, 9.4.5).
`timescale 1ns/1ns
package pk;
  typedef struct { int q[$]; int a[string]; string s; int v; } e_t;
  typedef struct { e_t big[20]; int n; } m_t;
  m_t pr;
endpackage
import pk::*;
module tb;
  m_t mr;
  int i, j;

  task static fill(output m_t s);
    s.big[19].v = 2;
    s.big[4].q = '{21};
    s.big[15].q = '{61};
    s.big[15].a["k"] = 6;
    s.big[15].s = "fifteen";
    s.big[15].v = 15;
    s.n = 9;
  endtask

  task static t1();
    m_t r, s;
    fill(s);
    r.big[19].v = 7;
    r.big <= s.big;
    r.big[19].v = 6;
    r.big[4].q.push_back(22);
    s.big[4].q.push_back(23);
    $display("t1a %0d %p", r.big[19].v, r.big[4].q);
    #1 $display("t1b %0d %p %s %p", r.big[19].v, r.big[4].q, r.big[15].s, s.big[4].q);
  endtask

  task static t2();
    m_t r, s;
    fill(s);
    r.big[15] <= s.big[15];
    r.big[15].v = 11;
    r.big[15].q.push_back(62);
    s.big[15].a["k"] = 0;
    $display("t2a %0d %p", r.big[15].v, r.big[15].q);
    #1 $display("t2b %0d %p %p %s", r.big[15].v, r.big[15].q, r.big[15].a, r.big[15].s);
    i = 15;
    j = 3;
    r.big[j] <= s.big[i];
    r.big[3].s = "late";
    #1 $display("t2c %s %p", r.big[3].s, r.big[3].q);
    r.big[5] <= s.big[4];
    r.big[5] <= s.big[15];
    #1 $display("t2d %p %s", r.big[5].q, r.big[5].s);
  endtask

  task static t3();
    m_t r, s;
    fill(s);
    pk::pr <= s;
    pk::pr.big[15].v = 10;
    pk::pr.big[15].q.push_back(52);
    #1 $display("t3a %0d %p %0d", pk::pr.big[15].v, pk::pr.big[15].q, pk::pr.n);
    mr.big <= s.big;
    mr.big[4].q.push_back(1);
    #1 $display("t3b %p", mr.big[4].q);
    mr.big[6] <= s.big[15];
    mr.big[6].s = "m";
    #1 $display("t3c %s %p", mr.big[6].s, mr.big[6].a);
    mr.big[7].q = '{70};
    r.big <= mr.big;
    r.big[7].q.delete();
    #1 $display("t3d %p", r.big[7].q);
  endtask

  task static t4();
    m_t r, s;
    fill(s);
    r.big <= #2 s.big;
    s.big[4].q.push_back(9);
    #1 $display("t4a %p", r.big[4].q);
    #2 $display("t4b %p", r.big[4].q);
    r.big[15] <= #2 s.big[15];
    s.big[15].s = "changed";
    #3 $display("t4c %s", r.big[15].s);
  endtask

  initial begin
    t1();
    t2();
    t3();
    t4();
    $finish;
  end
endmodule
