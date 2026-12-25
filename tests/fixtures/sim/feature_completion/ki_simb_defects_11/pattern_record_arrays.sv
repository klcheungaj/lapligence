// `%p` of fixed arrays of records whose members are all integral, real,
// enum or chandle values. In a printed value made only of such values, read
// from its own storage, each innermost row of such an array ends with a
// space at every place; anywhere else (a value holding a string, queue or
// handle, an object, a queue, dynamic or associative element printed alone
// or inside its container) only the array that is itself an element of a
// queue, dynamic or associative array has the space, after its outermost
// brace.
`timescale 1ns/1ns
typedef struct { int k; int v; } ii_t;
typedef struct packed { int k; int v; } pk_t;
typedef struct { int k; real r; } ir_t;
typedef enum { RED, GREEN } color_e;
typedef struct { ii_t e[2]; int n; } ri_t;
typedef struct { ri_t r; int n; } rri_t;
typedef struct { ii_t e[2]; string s; } rs_t;
typedef struct { rs_t r; int n; } rrs_t;
typedef struct { ri_t r; string s; } rsr_t;
typedef struct { ii_t e[2]; int q[$]; } rq_t;
typedef struct { ri_t r[2]; string s; } rra_t;
typedef struct { int a[2]; ii_t e[2]; string s; } mix_t;
typedef struct { pk_t e[2]; string s; } rp_t;
typedef struct { ir_t e[2]; string s; } rr_t;
typedef struct { ir_t e[2]; int n; } rir_t;
typedef struct { ii_t e[2][2]; int n; } r2i_t;
typedef struct { ii_t e[2][2][2]; int n; } r3_t;
typedef struct { ii_t e[2]; color_e c; } re_t;
class hp_c; int n; endclass
typedef struct { ii_t e[2]; hp_c h; } rh_t;
typedef ii_t ii2_t[2];
typedef ii_t ii22_t[2][2];
class ce_c; ii_t e[2]; int n; endclass
class cri_c;
  ri_t m;
  function ri_t get(); get.n = 5; endfunction
endclass
class crs_c; rs_t m; endclass
class cra_c; ri_t m[2]; endclass
class cq_c; ri_t q[$]; ii2_t a[$]; endclass
module tb;
  ii_t fa[2];
  ri_t ri;
  rri_t rri;
  rs_t rs;
  rrs_t rrs;
  rsr_t rsr;
  rq_t rq;
  rra_t rra;
  mix_t mix;
  rp_t rp;
  rr_t rr;
  rir_t rir;
  r2i_t r2i;
  r3_t r3;
  re_t re;
  rh_t rh;
  ce_c ce;
  cri_c cri;
  crs_c crs;
  cra_c cra;
  cq_c cq;
  ii2_t qa[$];
  ri_t qr[$];
  rs_t qs[$];
  ii2_t da[];
  ii2_t aa[string];
  ri_t ar[string];
  ri_t dr[];
  rri_t qrr[$];
  ri_t fr[2];
  rs_t fs[2];
  ii_t f2[2][2];
  r2i_t f2r[2];
  ii22_t d22[];
  ii22_t a22[string];
  int i;
  function automatic ri_t mk(); mk.n = 3; endfunction
  task automatic t_auto(); ri_t r; $display("a1 %p", r); endtask
  task automatic t_ref(ref ri_t r); $display("a2 %p", r); endtask
  task automatic t_in(input ri_t r); $display("a3 %p", r); endtask
  initial begin
    ce = new; cri = new; crs = new; cra = new; cq = new;
    qa.push_back(ri.e); qr.push_back(ri); qr.push_back(ri); qs.push_back(rs);
    da = new[1]; aa["a"] = ri.e; ar["b"] = ri; dr = new[1]; qrr.push_back(rri);
    cq.q.push_back(ri); cq.a.push_back(ri.e); d22 = new[1]; a22["x"] = d22[0];
    $display("1 %p", fa);
    $display("2 %p", ri);
    $display("3 %p", rri);
    $display("4 %p", rs);
    $display("5 %p", rrs);
    $display("6 %p", rsr);
    $display("7 %p", rq);
    $display("8 %p", rra);
    $display("9 %p", mix);
    $display("10 %p", rp);
    $display("11 %p", rr);
    $display("12 %p", rir);
    $display("13 %p", r2i);
    $display("14 %p", r3);
    $display("15 %p", re);
    $display("16 %p", rh);
    $display("17 %p", ce);
    $display("18 %p", cri);
    $display("19 %p", crs);
    $display("20 %p", cra);
    $display("21 %p", cq);
    $display("22 %p", qa);
    $display("23 %p", qr);
    $display("24 %p", qs);
    $display("25 %p", da);
    $display("26 %p", aa);
    $display("27 %p", ar);
    $display("28 %p", dr);
    $display("29 %p", qrr);
    $display("30 %p", fr);
    $display("31 %p", fs);
    $display("32 %p", f2);
    $display("33 %p", f2r);
    $display("34 %p", d22);
    $display("35 %p", a22);
    $display("36 %p", cri.m);
    $display("37 %p", crs.m);
    $display("38 %p", cra.m);
    $display("39 %p", ce.e);
    $display("40 %p", rs.e);
    $display("41 %p", r3.e);
    $display("42 %p", fr[1]);
    $display("43 %p", cra.m[1]);
    $display("44 %p", rri.r);
    $display("45 %p", rra.r);
    $display("46 %p", rra.r[0]);
    $display("47 %p", mk());
    $display("48 %p", cri.get());
    t_auto(); t_ref(ri); t_in(ri);
    i = 1;
    $display("49 %p", qr[0]);
    $display("50 %p", qr[i]);
    $display("51 %p", qr[$]);
    $display("52 %p", qs[0]);
    $display("53 %p", ar["b"]);
    $display("54 %p", dr[0]);
    $display("55 %p", cq.q[0]);
    $display("56 %p", qa[0]);
    $display("57 %p", cq.a[0]);
    $display("58 %p", d22[0]);
    $display("59 %p", fs[1]);
    $display("60 %s|%s|", $sformatf("%p", rs), $sformatf("%p", ri));
    $display("61 %s|%s|", $sformatf("%p", qr[0]), $sformatf("%p", qa[0]));
    $display("62 %p %p", rs, ri);
    $finish;
  end
endmodule
