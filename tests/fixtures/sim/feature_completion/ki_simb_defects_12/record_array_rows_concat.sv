// A module fixed array of integral records as an item of an unpacked array
// concatenation into a queue of such arrays, and a two-dimensional one
// pushed into a queue and copied back (SV 10.10, 7.10.2.6, 7.6).
module tb;
  typedef struct { int k; int v; } ii_t;
  typedef ii_t ii2_t[2];
  typedef ii_t ii23_t[2][3];
  ii2_t fa;
  ii2_t qa[$];
  ii23_t ga, gb;
  ii23_t qg[$];
  initial begin
    fa[0].k = 1; fa[1].v = 2;
    qa = {fa};
    $display("concat1 %0d %0d %0d", qa.size(), qa[0][0].k, qa[0][1].v);
    fa[1].v = 3;
    qa = {qa, fa, fa};
    $display("concat2 %0d %0d %0d %0d", qa.size(), qa[0][1].v, qa[1][1].v, qa[2][1].v);
    ga[1][2].v = 12; ga[0][1].k = 1; ga[1][0].k = -5;
    qg.push_back(ga);
    gb = qg[0];
    $display("2d %0d %0d %0d %0d %0d", qg[0][1][2].v, qg[0][0][1].k, gb[1][2].v, gb[0][1].k, gb[1][0].k);
    $finish;
  end
endmodule
