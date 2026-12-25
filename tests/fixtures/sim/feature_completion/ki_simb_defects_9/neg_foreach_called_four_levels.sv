// Boundary of `foreach_four_levels`: the selection of the walked container
// calls a function (`v1[f()][1][0]`). Each key step evaluates such a
// selection again (decision S12-D1), which the bound levels below the fixed
// level do not do, so llg rejects it with a located diagnostic; the
// industry-standard simulator prints "a 100 3".
`timescale 1ns/1ns
module tb;
  int v1[int][2][$][int];
  int n, calls;
  function automatic int f();
    calls++;
    return 5;
  endfunction
  initial begin
    begin
      int e[int];
      e[3] = 30;
      e[7] = 70;
      v1[5][1].push_back(e);
    end
    foreach (v1[f()][1][0][k]) n += v1[5][1][0][k];
    $display("a %0d %0d", n, calls);
    $finish;
  end
endmodule
