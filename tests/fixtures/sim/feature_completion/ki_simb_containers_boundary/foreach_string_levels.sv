// `foreach` with dynamic levels below a string key (IEEE 1800-2009 12.7.3):
// each level below the key counts the element its outer loop variables
// select, read at every bound test, and an associative level below walks
// its keys.
`timescale 1ns/1ns
module tb;
  int sqq[string][$][$];
  int sqa[string][$][int];
  int sdq[string][][$];
  initial begin
    sqq["x"] = '{'{1}, '{}, '{2, 3}};
    sqq["y"] = '{};
    sqq["z"] = '{'{4}};
    begin
      int e[int];
      sqa["p"].push_back(e);
      sqa["p"].push_back(e);
    end
    sqa["p"][1][7] = 70;
    sqa["p"][1][3] = 30;
    sdq["d"] = new[2];
    sdq["d"][1] = '{5, 6};
    foreach (sqq[s, i, j]) $display("a %s %0d %0d %0d", s, i, j, sqq[s][i][j]);
    foreach (sqa[s, i, k]) $display("b %s %0d %0d %0d", s, i, k, sqa[s][i][k]);
    foreach (sdq[s, i, j]) $display("c %s %0d %0d %0d", s, i, j, sdq[s][i][j]);
    foreach (sqq[s, i]) $display("d %s %0d %0d", s, i, sqq[s][i].size());
    $finish;
  end
endmodule
