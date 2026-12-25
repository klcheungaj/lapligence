// `%p` of a sub-record, a member array or one of its cells selected below
// an element of a queue, dynamic or associative array, with constant and
// run-time indices, also below a nested queue and a class property
// (SV 21.2.1.7).
typedef struct { int k; int v; } ii_t;
typedef struct { ii_t e[2]; int n; } r_t;
typedef struct { r_t r; string s; } rr_t;
typedef struct { string t; int w; } sw_t;
typedef struct { sw_t m; int z; } ms_t;
class holder;
  r_t q[$];
endclass
module tb;
  r_t qr[$];
  r_t ar[string];
  r_t da[];
  rr_t qrr[$];
  ms_t qm[$];
  r_t qq[$][$];
  holder h;
  int i;
  initial begin
    qr.push_back('{e: '{'{1, 2}, '{3, 4}}, n: 5});
    qr.push_back('{e: '{'{21, 22}, '{23, 24}}, n: 25});
    ar["b"] = '{e: '{'{6, 7}, '{8, 9}}, n: 10};
    da = new[2];
    da[1] = '{e: '{'{31, 32}, '{33, 34}}, n: 35};
    qrr.push_back('{r: '{e: '{'{11, 12}, '{13, 14}}, n: 15}, s: "x"});
    qm.push_back('{m: '{t: "tee", w: 41}, z: 42});
    qq.push_back(qr);
    h = new;
    h.q.push_back('{e: '{'{51, 52}, '{53, 54}}, n: 55});
    $display("1 %p", qr[0].e);
    $display("2 %p", ar["b"].e);
    $display("3 %p", qr[0].e[1]);
    $display("4 %p", qrr[0].r);
    $display("5 %p", qrr[0].r.e);
    $display("6 %p", da[1].e);
    i = 1;
    $display("7 %p", qr[i].e);
    $display("8 %p", qr[i].e[i]);
    $display("9 %p", qm[0].m);
    $display("10 %p", qq[0][1].e);
    $display("11 %p", h.q[0].e);
    $display("12 %s", $sformatf("%p", qr[1].e[0]));
    $display("13 %p %p", qr[0].e, qr[1].e[1]);
    $display("14 %p", qrr[0].r.e[0]);
    $display("15 %p", ar["b"].e[i]);
    $display("16 %p", da[i].e[i - 1]);
    $display("17 %p", qrr[0].r.e[i]);
    $finish;
  end
endmodule
