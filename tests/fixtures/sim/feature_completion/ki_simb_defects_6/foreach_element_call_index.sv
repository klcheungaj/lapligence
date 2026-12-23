// A foreach over an element selected by a call (`aq[next()][i]`) would call
// it at every bound test; it is rejected with its location.
`timescale 1ns/1ns
module tb;
  logic [7:0] aq[int][$];
  int calls;
  function automatic int next();
    calls++;
    return 5;
  endfunction
  initial begin
    aq[5] = '{8'h1, 8'h2};
    foreach (aq[next()][i]) $display("aq[5][%0d]=%h", i, aq[5][i]);
    $finish;
  end
endmodule
