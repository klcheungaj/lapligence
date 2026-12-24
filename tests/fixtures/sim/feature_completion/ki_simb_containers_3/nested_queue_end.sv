`timescale 1ns/1ns
module tb;
  int qq[$][$];
  int q3[$][$][$];
  int aq[int][$];
  int sq[string][$];
  int fq[2][$];
  int dq[][$];
  int x, y;
  initial begin
    qq = '{'{1, 2, 3}, '{4, 5}, '{6}};
    x = qq[0][$];
    y = qq[$][$];
    $display("a %0d %0d %0d %0d", x, y, qq[1][$-1], qq[$-1][$]);
    qq[0][$] = 30;
    qq[$][$] = 60;
    qq[1][$+1] = 55;
    $display("b %p", qq);
    q3 = '{'{'{1}, '{2, 3}}, '{'{4, 5, 6}}};
    $display("c %0d %0d %0d", q3[0][$][$], q3[$][0][$], q3[$][$][$-2]);
    q3[0][$][$] = 33;
    $display("d %p", q3[0]);
    aq[2] = '{7, 8, 9};
    $display("e %0d %0d", aq[2][$], aq[2][$-2]);
    aq[2][$] = 90;
    $display("f %p", aq[2]);
    sq["k"] = '{7, 8};
    $display("g %0d %0d", sq["k"][$], sq["k"][$-1]);
    sq["k"][$] = 80;
    $display("h %p", sq["k"]);
    fq[1] = '{9, 10, 11};
    $display("i %0d %0d", fq[1][$], fq[0].size());
    fq[1][$] = 110;
    $display("j %p", fq);
    dq = new[2];
    dq[1] = '{12, 13};
    $display("k %0d", dq[1][$]);
    x = 1;
    $display("l %0d %0d", qq[x][$], qq[x][$ - x]);
    $finish;
  end
endmodule
