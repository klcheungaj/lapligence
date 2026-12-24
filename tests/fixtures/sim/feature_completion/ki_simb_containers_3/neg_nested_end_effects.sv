// `$` in the index of a queue nested in an element whose selecting index has
// side effects: llg would evaluate the selection again for the size, so it
// rejects the form explicitly (see the readme).
`timescale 1ns/1ns
module tb;
  int qq[$][$];
  int n;
  function automatic int f();
    n++;
    return 0;
  endfunction
  initial begin
    qq = '{'{1, 2, 3}};
    $display("%0d %0d", qq[f()][$], n);
    $finish;
  end
endmodule
