// A module fixed array of integral records (also with four-state, signed and
// array members, 20 and 5,000 cells) pushed, inserted and assigned into
// queue, dynamic and associative arrays of such arrays, and an element of
// those copied back, blocking and nonblocking (SV 7.10.2, 7.6, 10.4.2).
module tb;
  typedef struct { int k; int v; } ii_t;
  typedef ii_t ii2_t[2];
  typedef struct { logic [3:0] a; shortint s; byte w[2]; } mx_t;
  typedef mx_t mx3_t[3];
  typedef struct { int k; } big_t;
  typedef big_t bigs_t[5000];
  typedef ii_t ii20_t[20];
  ii2_t fa, fb, fc;
  ii2_t qa[$];
  ii2_t da[];
  ii2_t aa[int];
  mx3_t ma, mb;
  mx3_t qm[$];
  bigs_t ba, bb;
  bigs_t qb[$];
  ii20_t ta, tb2;
  ii20_t qt[$];
  int got;
  bit ready;
  initial begin
    wait (ready);
    fc <= qa[1];
  end
  task automatic show_q(string tag);
    $write("%s size=%0d", tag, qa.size());
    foreach (qa[i]) $write(" [%0d]=%0d,%0d,%0d,%0d", i, qa[i][0].k, qa[i][0].v, qa[i][1].k, qa[i][1].v);
    $write("\n");
  endtask
  initial begin
    fa[0].k = 3; fa[0].v = -7; fa[1].k = 'h7fffffff; fa[1].v = 4;
    qa.push_back(fa);
    show_q("push_back");
    fa[1].v = 40;
    qa.push_front(fa);
    show_q("push_front");
    fa[0].k = 30;
    qa.insert(1, fa);
    show_q("insert");
    qa[2] = fa;
    show_q("element");
    qa.delete();
    qa.push_back(fa);
    fa[0].v = 9;
    qa.push_back(fa);
    show_q("again");
    da = new[2];
    da[1] = fa;
    $display("dyn %0d %0d %0d %0d", da[1][0].k, da[1][0].v, da[1][1].k, da[1][1].v);
    aa[5] = fa;
    $display("assoc %0d %0d", aa[5][0].v, aa[5][1].v);
    fb = qa[0];
    $display("from queue %0d %0d %0d %0d", fb[0].k, fb[0].v, fb[1].k, fb[1].v);
    fb = da[1];
    $display("from dyn %0d %0d", fb[0].v, fb[1].v);
    fb = aa[5];
    $display("from assoc %0d %0d", fb[0].k, fb[1].k);
    fa[1].v = 77;
    $display("copies %0d %0d", qa[1][1].v, fa[1].v);
    ma[0].a = 4'b10x1; ma[0].s = -2; ma[0].w[0] = 8'h81; ma[2].w[1] = -1;
    qm.push_back(ma);
    $display("mixed %b %0d %0d %0d %b %0d", qm[0][0].a, qm[0][0].s, qm[0][0].w[0], qm[0][2].w[1], qm[0][1].a, qm[0][1].s);
    mb = qm[0];
    $display("mixed back %b %0d %0d %0d", mb[0].a, mb[0].s, mb[0].w[0], mb[2].w[1]);
    ba[0].k = 1; ba[4999].k = 5; ba[2500].k = -3;
    qb.push_back(ba);
    bb = qb[0];
    $display("big %0d %0d %0d %0d", qb[0][4999].k, qb[0][2500].k, bb[0].k, bb[4999].k);
    ta[19].v = 19; ta[0].k = 1;
    qt.push_front(ta);
    tb2 = qt[0];
    $display("twenty %0d %0d %0d", qt[0][19].v, tb2[19].v, tb2[0].k);
    ready = 1;
    @(fc[1].v) got = fc[1].v;
    $display("nba %0d %0d", got, fc[0].k);
    $finish;
  end
endmodule
