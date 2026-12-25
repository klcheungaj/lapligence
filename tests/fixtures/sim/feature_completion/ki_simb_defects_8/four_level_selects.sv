// Selects four levels deep through a fixed level of an element that holds a
// container of containers (`v1[k][i][j][x]` on `int v1[int][2][$][int]`),
// and through a fixed level below a nested associative level
// (`v3[k][j][i][x]` on `int v3[int][int][2][$]`): writes, compound writes,
// reads, methods and whole writes of each level, run-time and constant
// indices, string keys (see the readme).
`timescale 1ns/1ns
module tb;
  int v1[int][2][$][int];
  int v2[$][2][int][int];
  int v3[int][int][2][$];
  int v4[$][int][2][int];
  int v5[string][2][$][string];
  int k, i, j, x;
  initial begin
    begin int e[int]; v1[5][1].push_back(e); v1[5][1].push_back(e); end
    v1[5][1][0][7] = 70;
    v1[5][1][0][8] = 80;
    k = 5; i = 1; j = 1; x = 3;
    v1[k][i][j][x] = 13;
    v1[k][i][j][x] += 4;
    v1[k][i][j][x]++;
    $display("a %0d %0d %0d %0d %0d", v1[5][1][0][7], v1[k][i][j][x], v1[5][1][0].num(),
             v1[k][i].size(), v1[5][0].size());
    $display("b %0d %0d %0d", v1[k][i][j].exists(x), v1[k][i][j].exists(9), v1.num());
    v1[k][i][0].delete(7);
    $display("c %0d %0d", v1[5][1][0].num(), v1[5][1][0][8]);
    begin int e[2][int][int]; v2.push_back(e); end
    v2[0][1][3][4] = 34;
    v2[0][i][3][x] = v2[0][1][3][4] + 1;
    v2[0][0][x][x] = 33;
    $display("d %0d %0d %0d %0d %0d %0d", v2[0][1][3][4], v2[0][1][3][3], v2[0][1][3].num(),
             v2[0][1].num(), v2[0][0][3][3], v2[0][0].num());
    v3[1][2][1].push_back(5);
    v3[1][2][1].push_back(6);
    v3[1][2][0] = '{9};
    v3[k][x][i] = '{1, 2, 3};
    v3[k][x][i][2] *= 10;
    v3[1][2][1][0] = v3[1][2][1][1] + v3[k][x][i][2];
    $display("e %0d %0d %0d %0d %0d", v3[1][2][1][0], v3[1][2][1].size(), v3[1][2][0][0],
             v3[k][x][i][2], v3.num());
    $display("f %p %p %p", v3[1][2][1], v3[k][x][i], v3[k][x][0]);
    v3[k][x][i].pop_front();
    v3[k][x][i].insert(0, 7);
    $display("g %p %0d %0d", v3[k][x][i], v3[k].num(), v3[k][x][i][$]);
    begin int e[int][2][int]; v4.push_back(e); v4.push_back(e); end
    v4[0][4][1][6] = 46;
    v4[0][k][0][x] = 53;
    v4[0][k][0][x] -= 3;
    $display("h %0d %0d %0d %0d %0d", v4[0][4][1][6], v4[0][5][0][3], v4[0][4][1].num(),
             v4[0].num(), v4.size());
    begin int e[string]; v5["p"][0].push_back(e); end
    v5["p"][0][0]["q"] = 1;
    v5["p"][0][0]["r"] += 2;
    $display("i %0d %0d %0d %p", v5["p"][0][0]["q"], v5["p"][0][0]["r"], v5["p"][0][0].num(),
             v5["p"][0][0]);
    $finish;
  end
endmodule
