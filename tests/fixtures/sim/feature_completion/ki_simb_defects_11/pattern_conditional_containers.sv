// `%p` of a conditional operator whose value is a queue, dynamic or
// associative array: of plain variables, a queue nested in an associative
// array, class properties, a call result, a nested conditional, elements of
// strings, records and handles, a row of a fixed array of queues, a
// `$sformatf` text, a run-time index and an ambiguous condition, which
// merges the arms element by element.
`timescale 1ns/1ns
typedef struct { int k; string s; } ks_t;
class item_c; int v; function new(int v); this.v = v; endfunction endclass
class holder_c;
  int q[$];
  int t[$];
  function void show(bit c); $display("10 %p", c ? q : this.t); endfunction
endclass
module tb;
  int qq[int][$];
  int t[$], u[$], e[$], v6[$];
  int d1[], d2[];
  int a1[string], a2[string];
  string sq[$], sr[$];
  ks_t rq[$], rr[$];
  item_c hq[$], hr[$];
  int qf[2][$];
  holder_c h;
  bit c, d;
  logic x;
  int i;
  function automatic int f_dummy(); return 0; endfunction
  typedef int iq_t[$];
  function automatic iq_t mk(int n); for (int j = 0; j < n; j++) mk.push_back(j); endfunction
  initial begin
    t = '{1, 2}; u = '{3}; v6 = '{6}; qq[5] = '{7, 8, 9};
    d1 = new[2]; d1[1] = 4; d2 = new[1];
    a1["a"] = 1; a2["b"] = 2; a2["c"] = 3;
    sq = '{"x", "y"}; sr = '{"z"};
    begin ks_t r1, r2; r1.k = 1; r1.s = "p"; r2.k = 2; r2.s = "q"; rq.push_back(r1); rr.push_back(r2); end
    begin item_c it; it = new(5); hq.push_back(it); hr.push_back(null); end
    qf[1] = '{6};
    h = new; h.q = '{11}; h.t = '{12, 13};
    c = 1; d = 0;
    $display("1 %p", c ? t : u);
    $display("2 %p", d ? t : u);
    $display("3 %p", c ? qq[5] : t);
    $display("4 %p", d ? qq[5] : t);
    $display("5 %p %p", c ? d1 : d2, d ? d1 : d2);
    $display("6 %p %p", c ? a1 : a2, d ? a1 : a2);
    $display("7 %p %p", c ? sq : sr, d ? rq : rr);
    $display("8 %p", d ? hq : hr);
    $display("9 %p", c ? (d ? t : u) : qq[5]);
    h.show(1); h.show(0);
    $display("11 %p", c ? h.q : t);
    $display("12 %p", c ? mk(3) : t);
    $display("14 %p", c ? qf[1] : e);
    $display("16 %s|", $sformatf("%p", d ? t : u));
    i = 5;
    $display("17 %p", c ? qq[i] : e);
    x = 1'bx;
    $display("18 %p", x ? t : v6);
    u = '{1, 5};
    $display("19 %p", x ? t : u);
    $display("20 %p", x ? d1 : d2);
    c = 0;
    #1;
    c = 1;
    $display("22 %p", c ? e : t);
    $finish;
  end
endmodule
