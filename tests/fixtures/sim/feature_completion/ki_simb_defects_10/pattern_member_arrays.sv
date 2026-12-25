// `%p` of fixed arrays of records holding a string, a queue or a handle,
// and of fixed arrays of queues: a space follows such an array where it is
// an element or a member of the printed value, of an element or of an
// object, not where it is a member of a record that is itself a member.
`timescale 1ns/1ns
typedef struct { int k; string t; } in_t;
typedef struct { int k; int q[$]; } iq_t;
typedef struct { in_t e[2]; string s; } rq_t;
typedef struct { iq_t e[2]; int n; } rc_t;
typedef struct { rq_t r; int n; } rr_t;
typedef struct { rr_t w; int n; } rrr_t;
typedef struct { in_t e[2]; } w_t;
typedef struct { int fq[2][$]; int n; } fc_t;
typedef struct { fc_t r; int n; } rfc_t;
class hp_c; int n; endclass
typedef struct { int k; hp_c h; } ih_t;
typedef struct { ih_t e[2]; int n; } rh_t;
typedef struct { rh_t r; int n; } rrh_t;
typedef struct { rq_t a[2]; int n; } arq_t;
class holder_c; rq_t m; endclass
class hc_c; rc_t m; endclass
class he_c; in_t e[2]; int n; endclass
class hr_c; rr_t m; endclass
class ho_c; rq_t q[$]; endclass
class cf_c; fc_t m; endclass
class ca_c; arq_t m; endclass
module tb;
  holder_c h;
  hc_c hc;
  he_c he;
  hr_c hr;
  ho_c ho;
  cf_c cf;
  ca_c ca;
  rq_t r;
  rc_t rc;
  rr_t rr;
  rrr_t rrr;
  rq_t qr[$];
  rr_t qrr[$];
  in_t qd[$][2];
  w_t wa[2];
  in_t fe[2];
  fc_t f;
  rfc_t rf;
  rfc_t qrf[$];
  rh_t rh;
  rrh_t rrh;
  arq_t ar;
  string text;
  initial begin
    h = new; hc = new; he = new; hr = new; ho = new; cf = new; ca = new;
    r.e[1].t = "x";
    rr.r.s = "y";
    qr.push_back(r);
    qrr.push_back(rr);
    qd.push_back(wa[0].e);
    ho.q.push_back(r);
    f.fq[0] = '{1};
    rf.r.fq[0] = '{2};
    cf.m.fq[0] = '{3};
    hr.m.r.e[0].k = 4;
    qrf.push_back(rf);
    $display("1 %p", h);
    $display("2 %p", h.m);
    $display("3 %p", r);
    $display("4 %p", hc);
    $display("5 %p", rc);
    $display("6 %p", he);
    $display("7 %p", hr);
    $display("8 %p", rr);
    $display("9 %p", rrr);
    $display("10 %p", qr);
    $display("11 %p", qrr);
    $display("12 %p", qd);
    $display("13 %p", wa);
    $display("14 %p", fe);
    $display("15 %p", h.m.e);
    $display("16 %p", ho);
    $display("17 %p", f);
    $display("18 %p", rf);
    $display("19 %p", cf);
    $display("20 %p", qrf);
    $display("21 %p", rh);
    $display("22 %p", rrh);
    $display("23 %p", ar);
    $display("24 %p", ca);
    text = $sformatf("%p|%p", hr, rr.r);
    $display("25 %s", text);
    $finish;
  end
endmodule
