// `foreach` over a container selected inside a container that a fixed level
// of an element holds, four levels deep (see the readme): constant and
// run-time selectors, string keys, a fixed level below a nested associative
// level, a body that writes the walked elements, and two loop variables.
`timescale 1ns/1ns
module tb;
  int v1[int][2][$][int];
  int v2[$][2][int][int];
  int v3[int][int][2][$];
  int v5[string][2][$][string];
  int n, a, b, c;
  string s;
  initial begin
    begin
      int e[int];
      e[3] = 30;
      e[7] = 70;
      v1[5][1].push_back(e);
      e[9] = 90;
      v1[5][1].push_back(e);
    end
    n = 0;
    foreach (v1[5][1][0][k]) n += v1[5][1][0][k] + k;
    $display("a %0d", n);
    a = 5; b = 1; c = 1;
    n = 0;
    foreach (v1[a][b][c][k]) n += v1[a][b][c][k];
    $display("b %0d", n);
    foreach (v1[5][1][1][k]) v1[5][1][1][k] += 1;
    $display("c %0d %0d %0d", v1[5][1][1][3], v1[5][1][1][7], v1[5][1][1][9]);
    n = 0;
    foreach (v1[5][1][i, k]) n += i * 1000 + k;
    $display("d %0d", n);
    begin
      int e[2][int][int];
      v2.push_back(e);
    end
    v2[0][1][3][4] = 34;
    v2[0][1][3][6] = 36;
    n = 0;
    foreach (v2[0][1][3][x]) n += x * v2[0][1][3][x];
    $display("e %0d", n);
    v3[1][2][1] = '{5, 6, 7};
    n = 0;
    foreach (v3[1][2][1][i]) n += (i + 1) * v3[1][2][1][i];
    $display("f %0d", n);
    begin
      int e[string];
      e["p"] = 1;
      e["q"] = 2;
      v5["x"][0].push_back(e);
    end
    foreach (v5["x"][0][0][key]) s = {s, key};
    $display("g %s", s);
    $finish;
  end
endmodule
