// `$cast` into an element of an array nested in a container element, whose
// source calls a function that changes the destination's selector (see the
// readme): the destination is located in argument order, before the call,
// in `$display`, `void'`, an `if` condition and a statement of its own;
// `$swrite` writes its destination after reading a nested element.
`timescale 1ns/1ns
class base;
  int a;
  function new(int x = 0);
    a = x;
  endfunction
endclass
class der extends base;
  function new(int x = 0);
    super.new(x);
  endfunction
endclass
module tb;
  der nest[string][int];
  der qq[$][$];
  int aq[int][int][$];
  int k;
  string s;
  function automatic base mk(int v, int next);
    der d;
    k = next;
    d = new(v);
    return d;
  endfunction
  initial begin
    k = 1;
    $display("a %0d", $cast(nest["a"][k], mk(7, 2)));
    $display("b %0d %0d %0d", nest["a"].exists(1), nest["a"].exists(2), nest["a"][1].a);
    k = 1;
    void'($cast(nest["b"][k], mk(8, 2)));
    $display("c %0d %0d", nest["b"].exists(1), nest["b"].exists(2));
    k = 1;
    if ($cast(nest["c"][k], mk(9, 2)))
      $display("d %0d %0d", nest["c"].exists(1), nest["c"].exists(2));
    qq = '{'{null}, '{null}};
    k = 0;
    $display("e %0d", $cast(qq[k][0], mk(3, 1)));
    $display("f %0d %0d", qq[0][0] != null, qq[1][0] != null);
    aq[5][2] = '{50, 51};
    k = 5;
    $swrite(s, "%p", aq[k][2]);
    $display("g %s", s);
  end
endmodule
