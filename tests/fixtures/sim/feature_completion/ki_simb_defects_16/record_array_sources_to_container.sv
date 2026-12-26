// A dynamic array or queue from fixed arrays of records of integral members
// and of reals that are no whole module array variable: arrays of a static
// and an automatic task, constant slices, rows of a two-dimensional array, a
// member array of a module record (also of 20 cells), `new[]` initializers
// that truncate and pad, and concatenations of whole arrays, slices, rows,
// elements and queue slices, also of 800 and 1000 cells. Ascending ranges
// only: descending ones are decision S07-D21.
module tb;
  typedef struct { int a; int b; } p_t;
  typedef struct { int a; logic [3:0] v; } x_t;
  typedef struct { p_t m[3]; p_t big[20]; real rm[2]; int n; } h_t;
  p_t d[];
  p_t q[$];
  x_t xq[$];
  p_t arr[3];
  p_t many[1000];
  p_t a2[2][3];
  x_t xarr[4];
  real r3[3];
  real rq[$];
  real rd[];
  int iarr[3] = '{7, 8, 9};
  int id[];
  h_t s;
  task automatic t_auto();
    p_t la[2];
    real lr[2];
    x_t lx[3];
    la[1] = '{5, 6};
    lr[0] = 1.5; lr[1] = -2.0;
    lx[2] = '{7, 4'b1x01};
    d = la; $display("f1 %0d %p", d.size(), d);
    q = la; $display("f2 %0d %p", q.size(), q);
    rq = lr; $display("f2r %p", rq);
    xq = lx; $display("f2x %0d %0d %b", xq.size(), xq[2].a, xq[2].v);
    q = {la, arr[0]}; $display("f2c %p", q);
  endtask
  task t_static();
    p_t ls[2];
    ls[0] = '{8, 9};
    d = ls; $display("f13 %0d %p", d.size(), d);
  endtask
  initial begin
    foreach (arr[k]) arr[k] = '{k + 1, k * 10};
    foreach (many[k]) many[k] = '{k, -k};
    foreach (a2[i, j]) a2[i][j] = '{i * 10 + j, j};
    foreach (xarr[k]) xarr[k] = '{k, 4'bx0z1};
    foreach (r3[k]) r3[k] = k + 0.5;
    foreach (s.m[k]) s.m[k].a = 20 + k;
    foreach (s.big[k]) s.big[k] = '{k, 100 - k};
    s.rm[1] = 2.25;
    t_auto();
    t_static();
    q = arr[1:2]; $display("f3 %0d %p", q.size(), q);
    rq = r3[0:1]; $display("f4 %p", rq);
    d = new[3](arr); $display("f5 %0d %p", d.size(), d);
    d = new[5](arr); $display("f6 %0d %p", d.size(), d);
    d = new[2](arr); $display("f7 %0d %p", d.size(), d);
    q = {arr, arr[0]}; $display("f8 %0d %p", q.size(), q);
    d = {arr, arr}; $display("f9 %0d %p", d.size(), d[5]);
    d = s.m; $display("f10 %0d %p", d.size(), d);
    d = a2[1]; $display("f11 %0d %p", d.size(), d);
    q = a2[0]; $display("f12 %0d %p", q.size(), q);
    q = s.big; $display("f16 %0d %p %p", q.size(), q[0], q[19]);
    rd = s.rm; $display("f17 %p", rd);
    q = {q[0:1], a2[1], arr[2:2]}; $display("f18 %p", q);
    xq = xarr[1:3]; $display("f19 %0d %0d %b", xq.size(), xq[0].a, xq[2].v);
    rd = new[4](r3); $display("f20 %p", rd);
    rq = {r3, r3[1:2]}; $display("f21 %p", rq);
    q = many[100:899]; $display("f22 %0d %p %p", q.size(), q[0], q[799]);
    id = new[2](iarr); $display("f24 %p", id);
    d = new[1001](many); $display("f23 %0d %p %p", d.size(), d[999], d[1000]);
    $finish;
  end
endmodule
