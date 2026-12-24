`timescale 1ns/1ns
module tb;
  int v[int][2][int];
  int q[$][2][int];
  int k, x;
  initial begin
    v[1][0][1] = 10; v[1][0][3] = 30; v[1][1][2] = 20;
    v[2] = v[1];
    q.push_back(v[1]);
    q[0][0] = v[2][1];
    $display("b %0d %0d", q[0][0].num(), q[0][0][2]);
    if (v[1][0].first(k)) $display("c %0d", k);
    if (v[1][0].next(k)) $display("d %0d", k);
    if (q[0][1].last(k)) $display("e %0d", k);
    x = 0;
    foreach (v[1][i, j]) x += v[1][i][j];
    $display("f %0d", x);
    foreach (q[n, i, j]) $display("g %0d %0d %0d %0d", n, i, j, q[n][i][j]);
    foreach (v[n, i, j]) $display("h %0d %0d %0d %0d", n, i, j, v[n][i][j]);
    $finish;
  end
endmodule
