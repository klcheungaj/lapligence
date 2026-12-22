// foreach over an element of a nested container (SV 12.7.3): each source
// form names one element whose dimensions the loop variables walk.
`timescale 1ns/1ns
module tb;
  typedef struct { int q[$]; int v; } s_t;
  class C;
    int aq[int][$];
    function void show(int k);
      foreach (aq[k][i]) $display("C.aq[%0d][%0d]=%0d", k, i, aq[k][i]);
    endfunction
  endclass
  logic [7:0] aq[int][$];
  int ad[int][];
  int aqs[string][$];
  int fq[3][$];
  int fd[2][];
  int fa[2][int];
  int qq[$][$];
  int dd[][];
  int qf[$][3];
  int af[int][2][$];
  int aqq[int][$][$];
  int aaq[int][int][$];
  int qaq[$][int][$];
  int fq2[2][3][$];
  s_t as[int];
  int sqq[string][$][$];
  logic [64:0] wq[longint][$];
  bit [3:0] nib[byte][];
  string sa[int];
  string sq[$];
  C c;
  byte k8;
  int n;
  function automatic void fx(ref int x[int][$], input int key);
    foreach (x[key][i]) $display("fx x[%0d][%0d]=%0d", key, i, x[key][i]);
  endfunction
  task automatic tl();
    int loc[int][$];
    loc[3] = '{30, 31};
    foreach (loc[3][i]) $display("tl loc[3][%0d]=%0d", i, loc[3][i]);
  endtask
  initial begin
    aq[5] = '{8'h1, 8'h2, 8'h3}; aq[-7] = '{8'h9};
    foreach (aq[5][i]) $display("aq[5][%0d]=%h", i, aq[5][i]);
    foreach (aq[-7][i]) $display("aq[-7][%0d]=%h", i, aq[-7][i]);
    n = 0; foreach (aq[6][i]) n++;
    $display("aq[6] n=%0d num=%0d exists=%0d", n, aq.num(), aq.exists(6));
    k8 = 5;
    foreach (aq[k8][i]) $display("aq[k8][%0d]=%h", i, aq[k8][i]);
    foreach (aq[5][i, b]) if (aq[5][i][b]) $display("aq[5][%0d][%0d]=1", i, b);
    ad[2] = new[2]; ad[2][1] = 21;
    foreach (ad[2][i]) $display("ad[2][%0d]=%0d", i, ad[2][i]);
    aqs["x"].push_back(3); aqs["x"].push_back(4);
    foreach (aqs["x"][i]) $display("aqs[x][%0d]=%0d", i, aqs["x"][i]);
    fq[1].push_back(11); fq[1].push_back(12); fq[2].push_back(20);
    foreach (fq[1][i]) $display("fq[1][%0d]=%0d", i, fq[1][i]);
    foreach (fq[0][i]) $display("fq[0][%0d]=%0d (empty)", i, fq[0][i]);
    fd[1] = new[3]; fd[1][0] = 7; fd[1][2] = 9;
    foreach (fd[1][i]) $display("fd[1][%0d]=%0d", i, fd[1][i]);
    fa[1][30] = 3; fa[1][10] = 1; fa[0][5] = 0;
    foreach (fa[1][k]) $display("fa[1][%0d]=%0d", k, fa[1][k]);
    qq.push_back('{}); qq.push_back('{5, 6});
    foreach (qq[1][i]) $display("qq[1][%0d]=%0d", i, qq[1][i]);
    foreach (qq[0][i]) $display("qq[0][%0d]=%0d (empty)", i, qq[0][i]);
    dd = new[2]; dd[0] = new[1]; dd[0][0] = 44;
    foreach (dd[0][i]) $display("dd[0][%0d]=%0d", i, dd[0][i]);
    qf.push_back('{1, 2, 3}); qf.push_back('{4, 5, 6});
    foreach (qf[1][i]) $display("qf[1][%0d]=%0d", i, qf[1][i]);
    af[3][1].push_back(31); af[3][1].push_back(32); af[3][0].push_back(30);
    foreach (af[3][1][i]) $display("af[3][1][%0d]=%0d", i, af[3][1][i]);
    foreach (af[4][1][i]) $display("af[4] missing %0d", i);
    $display("af.num=%0d", af.num());
    aqq[8] = '{'{1}, '{2, 3}};
    foreach (aqq[8][1][i]) $display("aqq[8][1][%0d]=%0d", i, aqq[8][1][i]);
    foreach (aqq[8][j, i]) $display("aqq[8][%0d][%0d]=%0d", j, i, aqq[8][j][i]);
    foreach (aqq[8][j]) $display("aqq[8][%0d].size=%0d", j, aqq[8][j].size());
    aaq[1][2].push_back(12); aaq[1][4].push_back(14); aaq[1][4].push_back(15);
    foreach (aaq[1][k]) $display("aaq[1][%0d].size=%0d", k, aaq[1][k].size());
    foreach (aaq[1][4][i]) $display("aaq[1][4][%0d]=%0d", i, aaq[1][4][i]);
    foreach (aaq[1][k, i]) $display("aaq[1][%0d][%0d]=%0d", k, i, aaq[1][k][i]);
    foreach (aaq[2][4][i]) $display("missing aaq[2][4][%0d]", i);
    foreach (aaq[1][5][i]) $display("missing aaq[1][5][%0d]", i);
    qaq.push_back(aaq[1]);
    foreach (qaq[0][4][i]) $display("qaq[0][4][%0d]=%0d", i, qaq[0][4][i]);
    fq2[1][2].push_back(12); fq2[1][2].push_back(13); fq2[0][0].push_back(0);
    foreach (fq2[1][2][i]) $display("fq2[1][2][%0d]", i);
    foreach (fq2[0][0][i]) $display("fq2[0][0][%0d]", i);
    as[1].q = '{7, 8}; as[1].v = 3;
    foreach (as[1].q[i]) $display("as[1].q[%0d]=%0d", i, as[1].q[i]);
    sqq["a"] = '{'{1}, '{2, 3}};
    foreach (sqq["a"][1][i]) $display("sqq[a][1][%0d]=%0d", i, sqq["a"][1][i]);
    c = new; c.aq[2] = '{20, 21, 22};
    foreach (c.aq[2][i]) $display("c.aq[2][%0d]=%0d", i, c.aq[2][i]);
    c.show(2); c.show(9);
    fx(c.aq, 2);
    tl();
    wq[-64'sd3] = '{65'h1_0000_0000_0000_0001, 65'h0_ffff_ffff_ffff_ffff};
    foreach (wq[-3][i]) $display("wq[-3][%0d]=%h", i, wq[-3][i]);
    nib[-8'sd1] = new[3]; nib[-1][2] = 4'hc;
    foreach (nib[-1][i]) $display("nib[-1][%0d]=%h", i, nib[-1][i]);
    sa[2] = "hey"; sq.push_back("ab");
    foreach (sa[2][i]) begin string t; t = sa[2]; $display("sa[2][%0d]=%s", i, t[i]); end
    foreach (sq[0][i]) begin string t; t = sq[0]; $display("sq[0][%0d]=%s", i, t[i]); end
    foreach (sa[3][i]) $display("sa[3] missing %0d", i);
    foreach (aq[5][i]) begin if (i == 0) continue; $display("continue %0d", i); end
    foreach (aq[5][i]) begin if (i == 1) break; $display("break %0d", i); end
    $display("aq.num=%0d af.num=%0d aqq.num=%0d aaq.num=%0d sqq.num=%0d sa.num=%0d c.aq.num=%0d",
             aq.num(), af.num(), aqq.num(), aaq.num(), sqq.num(), sa.num(), c.aq.num());
    $finish;
  end
endmodule
