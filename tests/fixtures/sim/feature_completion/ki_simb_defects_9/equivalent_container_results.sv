// Container results and `ref` actuals of equivalent types declared apart
// (SV 6.22.2): a function result of a typedef'd nested container type
// assigned to a separately declared container of an equivalent type, at
// three levels, below associative, string-keyed and dynamic levels, between
// two typedefs, with fixed-array elements of other bounds, packed elements
// of another spelling and a nested queue bound the target lacks; a `ref`
// and a `const ref` formal of a typedef'd type bound to such a variable; and
// a result assigned to a nested element (see the readme).
`timescale 1ns/1ns
module tb;
  typedef int q3_t[$][$][$];
  typedef int aq_t[int][$];
  typedef int sq_t[string][$];
  typedef int dq_t[][$];
  typedef int a_t[$][$];
  typedef int b_t[$][$];
  typedef int row_t[1:2];
  typedef row_t rq_t[$];
  typedef bit [31:0] w_t;
  typedef w_t wq_t[$][$];
  typedef int bq_t[$][$:1];
  int q3[$][$][$];
  int r3[$][$][$];
  int ra[int][$];
  int rs[string][$];
  int rd[][$];
  b_t rb;
  int rr[$][0:1];
  int unsigned rw[$][$];
  int ru[$][$];
  int aq[int][int][$];
  int k;
  function automatic q3_t grow(q3_t v);
    v[0][0].push_back(9);
    return v;
  endfunction
  function automatic aq_t mka();
    aq_t v;
    v[3] = '{1, 2};
    v[-1] = '{4};
    return v;
  endfunction
  function automatic sq_t mks();
    sq_t v;
    v["x"] = '{5};
    return v;
  endfunction
  function automatic dq_t mkd();
    dq_t v = new[2];
    v[1] = '{6, 7};
    return v;
  endfunction
  function automatic a_t mkab();
    return '{'{1}, '{2, 3}};
  endfunction
  function automatic rq_t mkr();
    rq_t v;
    v.push_back('{8, 9});
    return v;
  endfunction
  function automatic wq_t mkw();
    return '{'{32'hffff_fffe}};
  endfunction
  function automatic bq_t mkb();
    return '{'{1, 2}, '{3}};
  endfunction
  function automatic aq_t pick();
    aq_t v;
    k = 1;
    v[0] = '{k};
    return v;
  endfunction
  task automatic add(ref q3_t a, input int x);
    a[0][0].push_back(x);
  endtask
  function automatic int total(const ref q3_t a);
    int s = 0;
    foreach (a[i, j, l]) s += a[i][j][l];
    return s;
  endfunction
  initial begin
    q3 = '{'{'{1, 2}}};
    r3 = grow(q3);
    $display("a %p", r3);
    ra = mka();
    rs = mks();
    rd = mkd();
    $display("b %0d %p %p %p %p", ra.num(), ra[3], ra[-1], rs, rd);
    rb = mkab();
    rr = mkr();
    rw = mkw();
    ru = mkb();
    $display("c %p %p %0d %p", rb, rr, rw[0][0], ru);
    add(r3, 4);
    $display("d %p %0d", r3, total(r3));
    k = 5;
    aq[k] = pick();
    $display("e %0d %0d %p", aq.num(), aq[5].num(), aq[5][0]);
    $finish;
  end
endmodule
