`timescale 1ns/1ns
module tb;
  typedef struct { int id; int m[int]; string s[string]; } rec_t;
  rec_t rf[2];
  int aa[int];
  string sa[string];
  int k;
  initial begin
    aa[1] = 10; aa[2] = 20; sa["x"] = "ex"; k = 1;
    rf[0].m[5] = 5;
    rf[0].m[6] = 6;
    #2 $display("a %0d %0d %0d %s", rf[1].m.num(), rf[1].m[2], rf[1].s.num(), rf[1].s["x"]);
    $display("b %0d %0d %0d", rf[0].m.num(), rf[0].m.exists(5), rf[0].id);
    $finish;
  end
  initial begin
    #1;
    rf[k].m <= aa;
    rf[k].s <= sa;
    rf[0].m <= rf[1].m;
  end
endmodule
