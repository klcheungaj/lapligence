// Class properties of record types with queue, dynamic and associative
// members (see the readme): members used through an explicit handle, `this`
// and inside methods, nested records and arrays of them, whole-record
// copies in both directions, value, `ref` and result transfers, shallow
// copies, derived classes, waits, `%p` of the property and of the object;
// and a member of an element of a subroutine record's member array.
`timescale 1ns/1ns
typedef struct {
  int q[$];
  int k;
} in_t;
typedef struct {
  string s;
  int q[$];
  int d[];
  int a[string];
} rq_t;
typedef struct {
  int q[$];
  in_t e[2];
  string s;
} re_t;
typedef struct {
  int qq[$][$];
  int r[$];
  in_t one;
} rn_t;
class holder_c;
  rq_t m;
  int k;
  function void add(int x);
    m.q.push_back(x);
    this.m.a["n"] = x;
  endfunction
  function int total();
    int t = 0;
    foreach (m.q[i]) t += m.q[i];
    return t;
  endfunction
  function string show();
    return $sformatf("%p", m);
  endfunction
endclass
class derived_c extends holder_c;
  function void more();
    m.d = new[2];
    m.d[1] = 7;
    add(9);
  endfunction
endclass
class elements_c;
  re_t m;
  function re_t get();
    return m;
  endfunction
  function void put(re_t v);
    m = v;
  endfunction
  task automatic grow(ref re_t v);
    v.q.push_back(v.q.size());
  endtask
endclass
class nested_c;
  rn_t m;
endclass
module tb;
  holder_c h, h2, hs[2];
  derived_c dd;
  elements_c x, y;
  nested_c n;
  rq_t r;
  re_t v;
  int w[$];
  function automatic int qsize(rq_t p);
    return p.q.size();
  endfunction
  function automatic rq_t make();
    rq_t p;
    p.s = "made";
    p.q = '{4, 5};
    return p;
  endfunction
  task automatic tr(ref re_t p);
    p.q.push_back(9);
  endtask
  function automatic int local_element();
    re_t p;
    p.e[1].q.push_back(3);
    p.e[1].q[0] = 5;
    return p.e[1].q[0];
  endfunction
  initial begin
    h = new;
    h.m.q.push_back(1);
    $display("a %0d", h.m.q.size());
    h.add(2);
    $display("b %0d %0d %0d", h.total(), h.m.a["n"], h.m.q[1]);
    h.m.s = "hi";
    r = h.m;
    $display("c %p", r);
    r.q.push_back(3);
    h.m = r;
    $display("d %p", h.m);
    $display("e %s", h.show());
    $display("f %p", h);
    h2 = new h;
    h2.m.q.push_back(8);
    $display("g %0d %0d", h.m.q.size(), h2.m.q.size());
    foreach (h.m.q[i]) $display("h %0d %0d", i, h.m.q[i]);
    hs[0] = new;
    hs[1] = new;
    hs[1].m.q = '{6, 7};
    $display("i %0d %0d", hs[0].m.q.size(), hs[1].m.q.size());
    dd = new;
    dd.more();
    $display("j %p", dd.m);
    $display("k %0d", qsize(h.m));
    h.m = make();
    $display("l %p", h.m);
    h.m.d = new[3];
    h.m.d[2] = 5;
    $display("m %0d %0d", h.m.d.size(), h.m.d[2]);
    h.m.q.delete();
    h.m.a.delete("n");
    w = {1, 2};
    h.m.q = w;
    h.m.q[0]++;
    $display("n %0d %0d %p %0d", h.m.a.num(), h.m.q == w, h.m.q, h.m.q.sum());
    x = new;
    y = new;
    x.m.q = '{1, 2};
    x.m.e[1].q.push_back(4);
    x.m.e[1].q[0] = 6;
    x.m.s = "x";
    tr(x.m);
    $display("o %p %0d %0d", x.m.q, x.m.e[1].q[0], x.m.e[0].q.size());
    v = x.get();
    $display("p %p %0d %s", v.q, v.e[1].q[0], v.s);
    v.q = '{7};
    y.put(v);
    y.m = x.m;
    y.m.q.push_back(3);
    $display("q %p %p %0d", x.m.q, y.m.q, y.m.e[1].q[0]);
    x.grow(x.m);
    x.m.e[0] = x.m.e[1];
    $display("r %p %0d", x.m.q, x.m.e[0].q[0]);
    n = new;
    n.m.qq = '{'{}, '{1}};
    n.m.r.push_back(5);
    n.m.one.q.push_back(8);
    $display("s %p", n);
    fork
      begin
        wait (x.m.q.size() > 4);
        $display("t %0d", x.m.q[4]);
      end
      #1 x.m.q.push_back(4);
    join
    $display("u %0d", local_element());
    $finish;
  end
endmodule
