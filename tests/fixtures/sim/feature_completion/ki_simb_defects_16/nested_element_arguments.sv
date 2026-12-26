// Record elements of nested dynamic arrays, queues and associative arrays
// of dynamic arrays passed whole as input arguments of functions and tasks:
// records of integral members, which travel as one packed value, at constant
// and run-time indices, also out of range of the inner array and in a larger
// expression, beside records with queue and string members, which travel as
// native values; also copied whole into a record variable and compared with
// one.
module tb;
  typedef struct { int a; logic [3:0] v; } p_t;
  typedef struct { int a; int q[$]; string s; } c_t;
  function automatic int f(p_t p); return p.a * 10 + p.v; endfunction
  function automatic int g(c_t c); return c.a + c.q.size() * 100; endfunction
  task automatic tc(input c_t c, output int n); n = c.q.size() + c.s.len() * 10; endtask
  task automatic tp(input p_t p, output int n); n = p.a + 1; endtask
  function automatic void fo(output p_t p); p.a = 77; p.v = 4'd7; endfunction
  function automatic void fio(inout p_t p); p.a += 1; endfunction
  p_t dd[][];
  c_t cd[][];
  p_t qq[$][$];
  p_t ad[int][];
  c_t cq[$][$];
  p_t x;
  c_t y;
  initial begin
    int n;
    dd = new[2];
    dd[1] = new[2];
    dd[1][1].a = 3; dd[1][1].v = 4'd2;
    $display("c1 %0d", f(dd[1][1]));
    cd = new[2];
    cd[1] = new[3];
    cd[1][2].a = 7; cd[1][2].q = '{1, 2, 3}; cd[1][2].s = "hi";
    $display("c2 %0d", g(cd[1][2]));
    tc(cd[1][2], n);
    $display("c3 %0d", n);
    qq.push_back({});
    qq[0].push_back(dd[1][1]);
    $display("c4 %0d", f(qq[0][0]));
    n = 1;
    $display("c5 %0d %0d", f(dd[n][n]), g(cd[n][n + 1]));
    ad[5] = new[3];
    ad[5][2].a = 9;
    $display("c6 %0d %0d", f(ad[5][2]), f(ad[6][0]));
    tp(dd[1][1], n);
    $display("c7 %0d", n);
    $display("c8 %0d %0d", f(dd[1][5]), g(cd[0][0]));
    cq.push_back({});
    cq[0].push_back(cd[1][2]);
    $display("c9 %0d", g(cq[0][0]));
    x = dd[1][1];
    y = cd[1][2];
    $display("c10 %0d %0d %0d", x.a, y.q.size(), f(x));
    n = 1;
    $display("c12 %0d %0d", f(dd[1][1]) + f(dd[0 + n][0]), g(cd[1][2]) == 307);
    $display("c13 %0d %0d %0d", dd[1][1] === x, x === dd[1][1], dd[1][0] === x);
    $display("c14 %0d", f(qq[0][n - 1]) + f(dd[n][n]));
  end
endmodule
