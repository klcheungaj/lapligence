// `==`, `!=`, `===` and `!==` between a whole fixed-array element of a
// queue, dynamic or associative array and a fixed-array variable, either
// order: cells of strings, handles, records, containers, records with
// container members and 4-state packed values, also in conditions and for
// missing elements (see the readme).
`timescale 1ns/1ns
module tb;
  class C;
    int v;
    string sq[$][2];
  endclass
  typedef struct { int a; string s; } rs_t;
  typedef struct { int a; int q[$]; } rq_t;
  string sq[$][2];
  string sa[string][2];
  string sd[][2];
  string s2q[$][2][2];
  string st[2], st2[2][2];
  C hq[$][2];
  C ht[2];
  rs_t rsq[$][2];
  rs_t rst[2];
  int afq[int][2][$];
  int qt[2][$];
  rq_t rqq[$][2];
  rq_t rqt[2];
  logic [3:0] lq[$][2];
  logic [3:0] lt[2];
  C h;
  int n;
  initial begin
    h = new;
    st = '{"a", "b"};
    sq.push_back(st); sq.push_back(st);
    sa["k"] = st;
    sd = new[1]; sd[0] = st;
    st2[1] = st;
    s2q.push_back(st2);
    h.sq.push_back(st);
    ht[0] = h; ht[1] = null;
    hq.push_back(ht);
    rst[0] = '{1, "x"}; rst[1] = '{2, "y"};
    rsq.push_back(rst);
    qt[0] = '{1, 2}; qt[1] = '{3};
    afq[5] = qt;
    rqt[0].a = 1; rqt[0].q = '{4, 5};
    rqq.push_back(rqt);
    lt = '{4'b1x01, 4'b0011};
    lq.push_back(lt);
    $display("a %0d %0d %0d", sq[0] == sq[1], sa["k"] == st, sd[0] == st);
    $display("b %0d %0d", s2q[0] == st2, h.sq[0] == st);
    $display("c %0d %0d %0d", afq[5] == qt, qt == afq[5], afq[5] !== qt);
    $display("d %0d %0d", rqq[0] == rqt, rqt != rqq[0]);
    $display("e %b %b %b", lq[0] == lt, lq[0] === lt, lq[0] !== lt);
    $display("f %0d %0d %0d %0d", hq[0] == ht, ht == hq[0], rsq[0] == rst, rst === rsq[0]);
    n = 0; if (sq[n] == st) $display("g %0d", n);
    n = 0; while (n < 2 && sq[n] == st) n++; $display("h %0d", n);
    st[0] = "z"; qt[1].push_back(6); rqt[0].q[1] = 7; ht[1] = h; rst[1].s = "w";
    $display("i %0d %0d %0d %0d", sa["k"] == st, afq[5] == qt, rqq[0] == rqt, sq[0] != st);
    $display("j %0d %0d %0d", hq[0] == ht, rsq[0] != rst, rst == rsq[0]);
    $display("k %0d %0d", sa["x"] == st, afq[9] == qt);
    $finish;
  end
endmodule
