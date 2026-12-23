// A write through a missing key, or through a queue level at its size,
// creates the entry or element it passes through (IEEE 1800-2009 7.8, 7.10.1).
`timescale 1ns/1ns
module tb;
  typedef logic [7:0] dq_t[$];
  typedef int da_t[];
  typedef int iq_t[$];
  typedef string sq_t[$];
  typedef real rq_t[$];
  typedef logic [64:0] wq_t[$];
  typedef struct { int a; logic [7:0] b; } rec_t;
  typedef rec_t recq_t[$];
  logic [7:0] dq[int][$];
  logic [7:0] dqd[int][$];
  int dd[int][];
  int ddd[int][];
  int qs[string][$];
  int qsd[string][$];
  string ss[int][$];
  real rr[int][$];
  logic [64:0] ww[longint][$];
  logic [64:0] wwd[longint][$];
  int aqq[int][$][$];
  rec_t rcq[int][$];
  int k;
  initial begin
    dq[9][0] = 8'h5;
    $display("dq: num=%0d size=%0d v=%h", dq.num(), dq[9].size(), dq[9][0]);
    dq[9][1] = 8'h6; dq[-2][0] = 8'h7;
    $display("dq: num=%0d size9=%0d v=%h %h first=%0d", dq.num(), dq[9].size(), dq[9][0], dq[9][1], dq.first(k));
    dqd = '{default: dq_t'{8'h11, 8'h22, 8'h33}};
    dqd[9][1] = 8'h5;
    $display("dqd: num=%0d size=%0d v=%h %h %h", dqd.num(), dqd[9].size(), dqd[9][0], dqd[9][1], dqd[9][2]);
    dqd[4][7] = 8'h6;
    $display("dqd4: num=%0d exists=%0d size=%0d", dqd.num(), dqd.exists(4), dqd[4].size());
    dqd[5][3] = 8'h44;
    $display("dqd5: size=%0d last=%h", dqd[5].size(), dqd[5][3]);
    dd[3][0] = 1;
    $display("dd: num=%0d exists=%0d size=%0d", dd.num(), dd.exists(3), dd[3].size());
    ddd = '{default: da_t'{7, 8}};
    ddd[3][0] = 1;
    $display("ddd: num=%0d size=%0d v=%0d %0d", ddd.num(), ddd[3].size(), ddd[3][0], ddd[3][1]);
    qs["k"][0] = 3;
    $display("qs: num=%0d size=%0d v=%0d", qs.num(), qs["k"].size(), qs["k"][0]);
    qsd = '{default: iq_t'{1, 2}};
    qsd["z"][1] = 9;
    $display("qsd: num=%0d size=%0d v=%0d %0d", qsd.num(), qsd["z"].size(), qsd["z"][0], qsd["z"][1]);
    ss[1][0] = "s";
    $display("ss: num=%0d size=%0d v=%s", ss.num(), ss[1].size(), ss[1][0]);
    rr[2][0] = 2.5;
    $display("rr: num=%0d size=%0d v=%f", rr.num(), rr[2].size(), rr[2][0]);
    ww[-64'sd1][0] = 65'h1_0000_0000_0000_0002;
    $display("ww: num=%0d size=%0d v=%h", ww.num(), ww[-1].size(), ww[-1][0]);
    wwd = '{default: wq_t'{65'h1_ffff_ffff_ffff_ffff}};
    wwd[7][0] = 65'h3;
    wwd[8][1] = 65'h4;
    $display("wwd: num=%0d %h size8=%0d %h", wwd.num(), wwd[7][0], wwd[8].size(), wwd[8][0]);
    aqq[1][0][0] = 5;
    $display("aqq: num=%0d size=%0d", aqq.num(), aqq[1].size());
    rcq[3][0].a = 4;
    $display("rcq: num=%0d size=%0d", rcq.num(), rcq[3].size());
    $finish;
  end
endmodule
