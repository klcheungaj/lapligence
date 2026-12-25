// Queue, dynamic and associative arrays whose elements are fixed arrays of
// 2049 to 4096 records with two integral members (`-D N=...`, 2049 by
// default): the cells of one element have more leaves than a native value
// keeps one by one, so the element is held as one item, as above 4096 cells.
// Copies in and out, equality, cell reads and writes and a pop.
module tb;
`ifndef N
`define N 2049
`endif
  typedef struct { int k; int v; } ii_t;
  typedef ii_t a_t[`N];
  a_t fa, fb;
  a_t qa[$];
  a_t da[];
  a_t aa[int];
  ii_t e;
  int i;
  initial begin
    fa[`N - 1].v = 5;
    fa[3].k = 2;
    fa[0].v = -1;
    qa.push_back(fa);
    fb = qa[0];
    $display("copy %0d %0d %0d", fb[`N - 1].v, fb[3].k, fb[0].v);
    $display("eq %0d %0d", qa[0] == fa, qa[0] != fa);
    qa[0][7].k = 9;
    i = `N - 1;
    e = qa[0][i];
    $display("cell %0d %0d %0d %0d", qa[0][7].k, e.v, qa[0][i].v, qa[0] == fa);
    da = new[2];
    da[1] = qa[0];
    aa[4] = da[1];
    $display("dyn %0d assoc %0d %0d", da[1][7].k, aa[4][`N - 1].v, aa[4] == qa[0]);
    fb = qa.pop_back();
    $display("pop %0d %0d %0d", fb[7].k, fb[`N - 1].v, qa.size());
  end
endmodule
