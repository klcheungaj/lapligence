// `%p` spacing of fixed arrays whose elements are containers or records
// holding strings, handles or containers: one space after the closing brace
// where such an array is an element or a member, not where it is the printed
// value itself, and after each inner row of a fixed array of containers, as
// the trusted commercial simulator prints them (decision S24-D2 leaves white
// space to the implementation; see the readme). Plain, enum and handle
// arrays keep their spacing.
`timescale 1ns/1ns
module tb;
  class C; int v; endclass
  class P; int f[2][$]; int g; endclass
  typedef enum { A, B } e_t;
  typedef struct { int a; int q[$]; } rq_t;
  typedef struct { int a; string s; } rs_t;
  typedef struct { int a; C h; } rh_t;
  typedef struct { int a; int f[2][$]; } rf_t;
  typedef struct { rs_t r[2]; int b; } rr_t;
  typedef struct { int k; rq_t m[2]; } rm_t;
  typedef struct { int k; int g[2][2][$]; } rg_t;
  int fq[2][$];
  string fa[2][string];
  int qfq[$][2][$];
  int afq[string][2][$];
  int dfq[][2][$];
  int ffq[2][2][$];
  int f3q[2][2][2][$];
  rq_t frq[2];
  rq_t qfrq[$][2];
  rs_t qfrs[$][2];
  rh_t qfrh[$][2];
  rs_t ffrs[2][2];
  rs_t qffrs[$][2][2];
  e_t qfe[$][2];
  C qfh[$][2];
  string qfs[$][2];
  int qfi[$][2];
  int fi[2];
  string fs[2];
  rf_t rf;
  rf_t qrf[$];
  rf_t frf[2];
  rr_t rr;
  rm_t rm;
  rm_t qrm[$];
  rg_t rg;
  P p;
  int fqq[2][$][$];
  int qfqq[$][2][$][$];
  int qfqf[$][2][$][2];
  initial begin
    fq[0] = '{1}; fa[1]["k"] = "v";
    qfq.push_back(fq); qfq.push_back(fq);
    afq["x"] = fq;
    dfq = new[1]; dfq[0] = fq;
    ffq[1] = fq;
    f3q[1][1] = fq;
    frq[0].a = 1; frq[0].q = '{2};
    qfrq.push_back(frq);
    begin rs_t e[2]; e[0] = '{1, "x"}; qfrs.push_back(e); ffrs[1] = e; qffrs.push_back(ffrs); end
    begin rh_t e[2]; e[0].a = 1; qfrh.push_back(e); end
    begin e_t e[2]; e = '{A, B}; qfe.push_back(e); end
    begin C e[2]; qfh.push_back(e); end
    begin string e[2]; e = '{"a", "b"}; qfs.push_back(e); fs = e; end
    fi = '{3, 4}; qfi.push_back(fi);
    rf.a = 1; rf.f[1] = '{4};
    qrf.push_back(rf);
    frf[0] = rf;
    rr.r[0] = '{3, "y"};
    rm.m[0].q = '{8};
    qrm.push_back(rm);
    rg.g[1][0] = '{5};
    p = new; p.f[1] = '{6};
    fqq[1] = '{'{1}, '{2}};
    qfqq.push_back(fqq);
    begin int e[2][$][2]; e[0] = '{'{1, 2}}; qfqf.push_back(e); end
    $display("01[%p]", fq);
    $display("02[%p]", fa);
    $display("03[%p]", qfq);
    $display("04[%p]", afq);
    $display("05[%p]", dfq);
    $display("06[%p]", ffq);
    $display("07[%p]", f3q);
    $display("08[%p]", frq);
    $display("09[%p]", qfrq);
    $display("10[%p]", qfrs);
    $display("11[%p]", qfrh);
    $display("12[%p]", ffrs);
    $display("13[%p]", qffrs);
    $display("14[%p] [%p] [%p] [%p]", qfe, qfh, qfs, qfi);
    $display("15[%p] [%p]", fi, fs);
    $display("16[%p]", rf);
    $display("17[%p]", qrf);
    $display("18[%p]", frf);
    $display("19[%p]", rr);
    $display("20[%p]", rm);
    $display("21[%p]", qrm);
    $display("22[%p]", rg);
    $display("23[%p]", p);
    $display("24[%p] [%p]", fqq, qfqq);
    $display("25[%p]", qfqf);
    $display("26[%p] [%p] [%p] [%p]", qfq[0], afq["x"], rf.f, rg.g);
    $display("27[%s]", $sformatf("%p", qfq));
    $finish;
  end
endmodule
