// Queue, dynamic and associative arrays whose elements are fixed arrays of
// records with integral members: an element compares with an array variable,
// a pop moves an element into one, and a cell of an element reads as a whole
// record at constant and run-time indices (SV 7.4.3, 7.10.2, 11.4.5).
`timescale 1ns/1ns
module tb;
  typedef struct { int k; int v; } ii_t;
  typedef ii_t ii2_t[2];
  typedef struct { logic [3:0] a; shortint s; } lx_t;
  typedef lx_t lx3_t[3];
  typedef real r3_t[3];
  ii2_t fa, fb, fc;
  ii2_t qa[$];
  ii2_t da[];
  ii2_t aa[int];
  lx3_t la, lb;
  lx3_t ql[$];
  r3_t ra, rb;
  r3_t qr[$];
  ii_t e;
  lx_t le;
  int i;
  bit go;

  initial begin
    wait (go);
    fc <= qa.pop_back();
    #1 $display("nba %0d %0d %0d", fc[0].k, fc[1].v, qa.size());
  end

  initial begin
    fa[0].k = 3; fa[0].v = -7; fa[1].k = 'h7fffffff; fa[1].v = 4;
    qa.push_back(fa);
    $display("eq %0d %0d %0d %0d", qa[0] == fa, qa[0] != fa, fa == qa[0], qa[0] === fa);
    fb = fa;
    fb[1].v = 5;
    $display("ne %0d %0d %0d", qa[0] == fb, qa[0] != fb, qa[0] !== fb);
    if (qa[0] == fa) $display("if eq");
    da = new[2];
    da[1] = fa;
    aa[5] = fb;
    $display("dyn %0d %0d assoc %0d %0d", da[1] == fa, da[0] == fa, aa[5] == fb, aa[5] == fa);
    e = qa[0][1];
    $display("cell %0d %0d", e.k, e.v);
    i = 0;
    e = qa[0][i];
    $display("run %0d %0d", e.k, e.v);
    fb[0] = qa[0][1];
    fb[1] = da[1][i];
    $display("rows %0d %0d %0d %0d", fb[0].k, fb[0].v, fb[1].k, fb[1].v);
    $display("cells %0d %0d %0d", qa[0][1] == fa[1], qa[0][i] == fa[1], aa[5][1] == e);
    qa.push_front(fb);
    fb = qa.pop_front();
    $display("front %0d %0d %0d", fb[0].k, fb[1].v, qa.size());
    fb = qa.pop_back();
    $display("back %0d %0d %0d", fb[0].v, fb[1].k, qa.size());
    la[0].a = 4'b10x1; la[0].s = -2; la[2].a = 4'bz010;
    ql.push_back(la);
    lb = la;
    $display("lx %0d %0d %0d", ql[0] === la, ql[0] == la, ql[0] === lb);
    lb[2].s = 1;
    $display("lx2 %0d %0d", ql[0] === lb, ql[0] !== lb);
    le = ql[0][2];
    $display("lx3 %b %0d %b", le.a, le.s, ql[0][0].a);
    lb = ql.pop_back();
    $display("lx4 %b %0d %0d", lb[0].a, lb[0].s, ql.size());
    ra[2] = 2.5;
    qr.push_back(ra);
    rb = qr.pop_back();
    $display("real %0.1f %0d", rb[2], qr.size());
    fa[1].v = 40;
    qa.push_back(fa);
    go = 1;
    #2 $finish;
  end
endmodule
