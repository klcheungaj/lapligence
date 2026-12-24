// `foreach` over a container element that is a fixed array of queues or
// dynamic arrays (`foreach (af[3][j, i])` on `int af[int][2][$]`; IEEE
// 1800-2009 12.7.3): the fixed levels count between their bounds and select
// the cell the level below sizes at every bound test, also below a string
// key and for several fixed levels.
`timescale 1ns/1ns
module tb;
  int af[int][2][$];
  int df[][3][];
  int qf2[$][2][2][$];
  int sf[string][2][$];
  int k;
  initial begin
    af[3][0] = '{1, 2};
    af[3][1] = '{3};
    af[5][1] = '{4};
    df = new[2];
    df[1][0] = '{7};
    df[1][2] = '{8, 9};
    qf2 = '{'{'{'{1}, '{}}, '{'{2, 3}, '{4}}}};
    sf["x"][1] = '{6, 5};
    foreach (af[3][j, i]) $display("a %0d %0d %0d", j, i, af[3][j][i]);
    k = 5;
    foreach (af[k][j, i]) $display("b %0d %0d %0d", j, i, af[k][j][i]);
    foreach (df[1][j, i]) $display("c %0d %0d %0d", j, i, df[1][j][i]);
    foreach (qf2[0][a, b, i]) $display("d %0d %0d %0d %0d", a, b, i, qf2[0][a][b][i]);
    foreach (sf["x"][j, i]) $display("e %0d %0d %0d", j, i, sf["x"][j][i]);
    foreach (af[k][j]) $display("g %0d %0d", j, af[k][j].size());
    $finish;
  end
endmodule
