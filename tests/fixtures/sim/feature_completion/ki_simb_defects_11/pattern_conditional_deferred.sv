// `$strobe` and `$monitor` read a conditional container argument when they
// print: at the end of the time step, with the condition and the arrays of
// that moment.
`timescale 1ns/1ns
module tb;
  int t[$], u[$];
  int qq[int][$];
  bit c;
  initial begin
    t = '{1, 2}; u = '{3}; qq[5] = '{7};
    c = 1;
    $strobe("%0t strobe %p", $time, c ? t : u);
    c = 0;
    u.push_back(4);
    #1;
    $monitor("%0t monitor %p", $time, c ? qq[5] : t);
    #1 t.push_back(5);
    #1 c = 1;
    #1 qq[5].push_back(8);
    #1 $finish;
  end
endmodule
