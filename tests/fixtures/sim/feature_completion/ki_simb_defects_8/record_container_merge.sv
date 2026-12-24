// An ambiguous `?:` between records with queue, dynamic and associative
// members merges each member element by element: positions to the larger
// size, keys to their union, an element one arm lacks merging with the
// element default (see the readme). Record variables, queue elements, a
// call arm, the target as an arm, nested containers, a member array of
// containers and a record nested in a record.
`timescale 1ns/1ns
module tb;
  typedef struct { int id; int m[int]; int q[$]; int d[]; string s[string]; } rec_t;
  typedef struct { int k; int qq[$][$]; int fa[2][int]; rec_t in; } out_t;
  rec_t r, s, t;
  rec_t rq[$];
  out_t o, p, u;
  logic c;
  // Integral keys are printed by hand: `%p` spells them differently
  // (decision S24-D2).
  function automatic string keys(int m[int]);
    string text = "";
    foreach (m[k]) text = {text, $sformatf(" %0d:%0d", k, m[k])};
    return text;
  endfunction
  function automatic string show(rec_t x);
    return $sformatf("%0d m%s q%p d%p s%p", x.id, keys(x.m), x.q, x.d, x.s);
  endfunction
  function automatic rec_t mk(int v);
    rec_t x;
    x.id = 1;
    x.m[v] = v;
    x.q.push_back(v);
    return x;
  endfunction
  initial begin
    r.id = 1; r.m[1] = 1; r.m[3] = 3; r.q = '{1, 2, 3}; r.d = new[2]; r.d[0] = 7;
    r.s["a"] = "x"; r.s["b"] = "y";
    s.id = 1; s.m[2] = 6; s.m[3] = 3; s.q = '{1, 5}; s.d = new[1]; s.d[0] = 7;
    s.s["b"] = "y"; s.s["c"] = "z";
    rq.push_back(r); rq.push_back(s);
    c = 1'bx;
    t = c ? r : s;
    $display("a %s", show(t));
    t = c ? rq[0] : rq[1];
    $display("b %s", show(t));
    t = c ? r : r;
    $display("c %s", show(t));
    t = c ? mk(6) : s;
    $display("d %s", show(t));
    t = c ? s : r;
    $display("e %s", show(t));
    t = r;
    t = c ? t : s;
    $display("f %s", show(t));
    o.k = 2; o.qq = '{'{1, 2}, '{3}}; o.fa[0][5] = 5; o.fa[1][6] = 6; o.in = r;
    p.k = 2; p.qq = '{'{1, 4}};       p.fa[0][5] = 5; p.fa[1][7] = 7; p.in = s;
    u = c ? o : p;
    $display("g %0d %p fa%s |%s %s", u.k, u.qq, keys(u.fa[0]), keys(u.fa[1]), show(u.in));
    c = 0;
    t = c ? r : s;
    $display("h %s", show(t));
    $finish;
  end
endmodule
