// `%p` of queue, dynamic or associative array values that name no variable
// (see the readme): queue slices at top level and of a queue nested in an
// element, with `$` and empty ranges, in `$display`, `$write`, `$sformatf`,
// `$sformat` and `$swrite`, in a loop, a condition and beside an argument
// with a call; a function result of a queue and of an associative type; and
// an array nested in an element printed into a string.
`timescale 1ns/1ns
module tb;
  typedef int q_t[$];
  typedef int a_t[string];
  int t[$];
  int qq[$][$];
  int aq[int][int][$];
  int k;
  string s;
  function automatic q_t f();
    return '{7, 8};
  endfunction
  function automatic a_t fa();
    a_t v;
    v["x"] = 1;
    v["y"] = 2;
    return v;
  endfunction
  function automatic int g();
    k = 2;
    return 1;
  endfunction
  initial begin
    t = '{1, 2, 3, 4};
    qq = '{'{5, 6, 7}};
    aq[5][2] = '{50, 51};
    aq[1][2] = '{10};
    k = 0;
    $display("a %p", t[1:2]);
    $display("b %p %p", t[1:$], t[0:0]);
    $display("c %p %p", qq[0][1:2], qq[0][1:$]);
    s = $sformatf("%p", t[1:2]);
    $display("d %s", s);
    $display("e %p %p", f(), fa());
    k = 5;
    s = $sformatf("%p", aq[k][2]);
    $display("f %s", s);
    k = 0;
    $display("g %0d %p", g(), t[k:k+1]);
    $write("h %p\n", t[3:5]);
    $display("i %p", t[2:1]);
    $sformat(s, "%p", t[2:3]);
    $display("j %s", s);
    $swrite(s, "%p", qq[0][0:0]);
    $display("k %s", s);
    k = 5;
    $sformat(s, "%p %0d", aq[k][2], aq[k][2][1]);
    $display("n %s", s);
    for (int i = 0; i < 3; i++) $display("l %p", t[i:i+1]);
    if ($sformatf("%p", t[0:1]) == "'{1, 2} ") $display("m yes");
    else $display("m no");
    $finish;
  end
endmodule
