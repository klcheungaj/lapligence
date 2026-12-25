// A whole-record nonblocking assignment to a static subroutine record whose
// 20-cell member array has queue and string members, and one with an
// intra-assignment delay: the cells take the values captured at issue when
// the update commits, after the blocking writes of the same time step
// (SV 10.4.2, 4.9.4, 9.4.5).
`timescale 1ns/1ns
module tb;
  typedef struct { int q[$]; string s; int v; } e_t;
  typedef struct { e_t big[20]; int n; } m_t;
  typedef struct { real r; int v; } f_t;
  typedef struct { f_t big[20]; int n; } p_t;
  task static t1();
    m_t r, s;
    s.big[19].q.push_back(1); s.big[19].s = "one"; s.big[19].v = 1; s.n = 1;
    #1;
    r <= s;
    r.big[19].q.push_back(2); r.big[19].s = "two"; r.big[19].v = 2; r.n = 2;
    $display("t1a size=%0d q0=%0d s=%s v=%0d n=%0d", r.big[19].q.size(), r.big[19].q[0],
             r.big[19].s, r.big[19].v, r.n);
    #1 $display("t1b size=%0d q0=%0d s=%s v=%0d n=%0d", r.big[19].q.size(), r.big[19].q[0],
                r.big[19].s, r.big[19].v, r.n);
  endtask
  task static t2();
    m_t r, s;
    s.big[18].q.push_back(3);
    r <= s;
    s.big[18].q.push_back(4); s.big[18].v = 4;
    r.big[18].q.push_back(5);
    #1 $display("t2 size=%0d q0=%0d v=%0d", r.big[18].q.size(), r.big[18].q[0], r.big[18].v);
  endtask
  task static t3();
    p_t r, s;
    s.big[17].v = 6;
    r <= #2 s;
    s.big[17].v = 60;
    #1 r.big[17].v = 7;
    $display("t3a v=%0d", r.big[17].v);
    #2 $display("t3b v=%0d", r.big[17].v);
  endtask
  task static t4();
    m_t r, s;
    s.big[16].q.push_back(8);
    r <= #2 s;
    s.big[16].q.push_back(80);
    #1 r.big[16].q.push_back(9);
    $display("t4a size=%0d q0=%0d", r.big[16].q.size(), r.big[16].q[0]);
    #2 $display("t4b size=%0d q0=%0d", r.big[16].q.size(), r.big[16].q[0]);
  endtask
  task static t5();
    m_t r, s1, s2;
    s1.big[15].q.push_back(10); s2.big[15].q.push_back(11); s2.big[15].q.push_back(12);
    r <= s1;
    r <= s2;
    r.big[15].q.push_back(13);
    #1 $display("t5 size=%0d q1=%0d", r.big[15].q.size(), r.big[15].q[1]);
  endtask
  function static int f6(int x);
    m_t r, s;
    if (x == 0) return r.big[14].q.size();
    s.big[14].q.push_back(x);
    r <= s;
    r.big[14].q.push_back(x); r.big[14].q.push_back(x);
    return r.big[14].q.size();
  endfunction
  task static t6();
    $display("t6a size=%0d", f6(14));
    #1 $display("t6b size=%0d", f6(0));
  endtask
  task static t7();
    m_t r, s;
    s.big[13].v = 15; s.big[13].s = "woke";
    #1 r <= s;
    @(r.big[13].v) $display("t7 %s at %0t v=%0d", r.big[13].s, $time, r.big[13].v);
  endtask
  initial begin
    t1(); t2(); t3(); t4(); t5(); t6();
    fork t7(); join
    $finish;
  end
endmodule
