// `$strobe` and `$monitor` of such selections read them when they print, and
// a run-time cell index out of range reads the default (SV 21.2.2, 21.2.3,
// 21.2.1.7, 7.4.6).
typedef struct { int k; int v; } ii_t;
typedef struct { ii_t e[2]; int n; } r_t;
module tb;
  r_t qr[$];
  int i;
  initial begin
    qr.push_back('{e: '{'{1, 2}, '{3, 4}}, n: 5});
    $strobe("s %p", qr[0].e);
    qr[0].e[1].v = 40;
    #1 $monitor("m %p", qr[0].e[1]);
    #1 qr[0].e[1].k = 30;
    #1 qr[0].n = 6;
    i = 5;
    $display("o %p", qr[0].e[i]);
    #1 $finish;
  end
endmodule
