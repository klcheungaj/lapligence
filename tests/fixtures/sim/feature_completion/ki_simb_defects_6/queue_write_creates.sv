// Writes through queue levels at their size append the element they pass
// through (IEEE 1800-2009 7.10.1); a dynamic level takes no new element.
`timescale 1ns/1ns
module tb;
  typedef struct { int a; logic [7:0] b; } rec_t;
  int qq[$][$];
  int qd[$][];
  int qqq[$][$][$];
  int dq[][$];
  rec_t rq[$];
  rec_t rqq[$][$];
  int qa[$][int];
  string sq[$][$];
  initial begin
    qq[0][0] = 5;
    $display("qq: size=%0d size0=%0d v=%0d", qq.size(), qq[0].size(), qq[0][0]);
    qq[1][1] = 6;
    $display("qq: size=%0d", qq.size());
    qq[1][0] = 7;
    $display("qq: size=%0d size1=%0d", qq.size(), qq[1].size());
    qd[0][0] = 1;
    $display("qd: size=%0d size0=%0d", qd.size(), qd[0].size());
    qqq[0][0][0] = 3;
    $display("qqq: size=%0d %0d %0d", qqq.size(), qqq[0].size(), qqq[0][0].size());
    dq = new[1];
    dq[0][0] = 4;
    $display("dq: size=%0d size0=%0d v=%0d", dq.size(), dq[0].size(), dq[0][0]);
    rq[0].a = 4;
    $display("rq: size=%0d a=%0d", rq.size(), rq[0].a);
    rqq[0][0].b = 8'h3;
    $display("rqq: size=%0d %0d", rqq.size(), rqq[0].size());
    qa[0][5] = 55;
    $display("qa: size=%0d num=%0d", qa.size(), qa[0].num());
    sq[0][0] = "x";
    rq[1].b = 8'h9;
    $display("rq: size=%0d b=%h", rq.size(), rq[1].b);
    qq[2][0] = 1; qq[2][1] = 2;
    qq[2][3] = 9;
    $display("qq2: size=%0d", qq[2].size());
    $display("sq: size=%0d %0d", sq.size(), sq[0].size());
    $finish;
  end
endmodule
