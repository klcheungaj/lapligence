// A queue, dynamic or associative member of a cell of a record member array
// of fewer than 16 cells selected at run time: `s.e[i].q` of a static and an
// automatic subroutine record, `mr.e[i].q` of a module record, `h.m.e[i].q`
// of a class property record and `m.e[k].q` in a method: methods, element
// reads and writes, whole copies between cells, `%p` and a descending range.
// A nonblocking write, and an index selecting no cell, which reads an empty
// array and writes nowhere (SV 7.4.6), also a constant one; `-D CLAUSES`
// adds these last forms.
`timescale 1ns/1ns
module tb;
  typedef struct { int q[$]; int d[]; int a[string]; int v; } e_t;
  typedef struct { e_t e[4]; int n; } m_t;
  typedef struct { e_t e[5:2]; int n; } r_t;
  class c;
    m_t m;
    function int add(int k);
      m.e[k].q.push_back(k);
      return m.e[k].q.size();
    endfunction
  endclass
  m_t mr;
  r_t rr;
  c h;
  int i, j, x, n, none;

  function automatic int f(int k);
    m_t s;
    s.e[k].q = '{k, k + 1};
    return s.e[k].q.size() + s.e[k].q[1];
  endfunction

  task automatic ta(int k);
    m_t s;
    s.e[k].q.push_back(k);
    s.e[k].q.push_back(s.e[k].q[0] + 1);
    s.e[k].d = new[2];
    s.e[k].d[1] = 7;
    s.e[k].a["x"] = k;
    $display("automatic %p %p %p %p", s.e[k].q, s.e[k].d, s.e[k].a, s.e[0].q);
  endtask

  task static ts();
    m_t s;
    i = 1;
    j = 2;
    s.e[i].q.push_back(5);
    s.e[i].q.push_back(6);
    s.e[j].q = s.e[i].q;
    s.e[j].q.push_back(s.e[i].q.pop_front());
    x = s.e[i].q.size() + s.e[j].q.size();
    $display("static %p %p %0d %0d", s.e[1].q, s.e[2].q, x, s.e[i].q[0]);
    s.e[i].q[0] = 9;
    $display("element %p %0d", s.e[1].q, s.e[j].q[2]);
`ifdef CLAUSES
    i = 7;
    s.e[i].q.push_back(1);
    s.e[i].d = new[3];
    $display("none %p %0d %0d %p", s.e[i].q, s.e[i].q.size(), s.e[i].d.size(), s.e[0].q);
    s.e[6].q.push_back(2);
    s.e[6].a["k"] = 1;
    $display("constant %p %0d %p", s.e[6].q, s.e[6].a.num(), s.e[3].q);
`endif
  endtask

  initial begin
    ts();
    ta(3);
    $display("function %0d", f(2));
    i = 1;
    mr.e[i].q.push_back(4);
    mr.e[i].a["k"] = 2;
    $display("module %p %0d %0d", mr.e[1].q, mr.e[i].a.num(), mr.e[i].a["k"]);
    rr.e[i + 2].q.push_back(8);
    $display("descending %p %p", rr.e[3].q, rr.e[i + 1].q);
    h = new;
    $display("method %0d %p", h.add(i), h.m.e[1].q);
    h.m.e[i].q.push_back(3);
    $display("handle %p %0d", h.m.e[i].q, h.m.e[i].q.size());
`ifdef CLAUSES
    mr.e[7].q = '{3};
    h.m.e[-1].q.push_back(4);
    $display("constant module %p %p %0d", mr.e[7].q, h.m.e[-1].q, mr.e[3].q.size());
`endif
    for (int k = 0; k < 4; k++) mr.e[k].q.push_back(10 + k);
    foreach (mr.e[k]) $display("cell %0d %p", k, mr.e[k].q);
    n = 2;
    none = 9;
  end

`ifdef CLAUSES
  initial begin
    #1 mr.e[n].q <= '{20};
    $display("before %p", mr.e[2].q);
    #1 $display("nba %p", mr.e[2].q);
    mr.e[none].q <= '{21};
    #1 $display("nba none %p %p", mr.e[2].q, mr.e[3].q);
  end
`endif
endmodule
