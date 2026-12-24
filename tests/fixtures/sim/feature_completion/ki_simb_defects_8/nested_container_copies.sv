// Copies and comparisons of containers nested three levels deep between
// variables declared apart, whose inner element types are declared twice:
// whole assignments of associative arrays and queues, a class property, a
// subroutine formal and result, a pushed element and equality (see the
// readme).
`timescale 1ns/1ns
module tb;
  typedef int q3_t[$][$][$];
  class C;
    int a3[int][int][int];
    int q3[$][$][$];
  endclass
  int a3[int][int][int], b3[int][int][int];
  int q3[$][$][$], r3[$][$][$];
  string s3[string][$][$], t3[string][$][$];
  int qa[$][int][int], ra[$][int][int];
  C h;
  q3_t w3;
  function automatic int total(input int x[int][int][int]);
    int sum = 0;
    foreach (x[i, j, k]) sum += x[i][j][k];
    return sum;
  endfunction
  function automatic q3_t grow(input int y[$][$][$]);
    y.push_back(y[0]);
    return y;
  endfunction
  initial begin
    a3[1][2][3] = 6; a3[1][2][4] = 7; a3[5][6][7] = 18;
    b3 = a3;
    b3[1][2][3] = 60;
    $display("a %0d %0d %0d %0d %0d", b3.num(), b3[1][2].num(), b3[1][2][3], a3[1][2][3], b3[5][6][7]);
    q3 = '{'{'{1, 2}, '{3}}, '{'{4}}};
    r3 = q3;
    r3[0][1].push_back(30);
    $display("b %0d %0d %0d %0d %p", r3.size(), r3[0].size(), r3[0][1].size(), q3[0][1].size(), r3);
    $display("c %0d %0d", q3 == r3, q3[1] == r3[1]);
    s3["k"] = '{'{"x", "y"}};
    t3 = s3;
    t3["k"][0][1] = "z";
    $display("d %s %s %0d", t3["k"][0][1], s3["k"][0][1], t3.num());
    begin int e[int][int]; e[2][3] = 23; qa.push_back(e); end
    ra = qa;
    ra.push_back(qa[0]);
    $display("e %0d %0d %0d", ra.size(), ra[1][2][3], qa.size());
    h = new;
    h.a3 = a3;
    h.q3 = q3;
    a3 = h.a3;
    $display("f %0d %0d %0d", h.a3[5][6][7], h.q3[1][0][0], a3.num());
    $display("g %0d %0d", total(a3), total(h.a3));
    w3 = grow(q3);
    $display("h %0d %0d", w3.size(), w3[2][0][1]);
    $finish;
  end
endmodule
