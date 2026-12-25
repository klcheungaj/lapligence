// A dynamic array or queue from a whole fixed array (SV 7.6) whose cells are
// records of integral members, held as packed images, or reals: the
// destination takes the array's size and its elements in order, and stays
// independent of the array. Module and class-property arrays of records
// with signed, four-state and packed-structure members, one cell and a
// thousand cells, reals and shortreals; destinations of a module, a class
// and a task, a queue with a bound, a declaration initializer, a
// dynamic-array formal, elements of a dynamic array and a queue of dynamic
// arrays, and a copy back. Descending ranges are decision S07-D21.
`timescale 1ns/1ns
module tb;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } pk_t;
  typedef struct { int a; byte b; logic [5:0] l; pk_t pk; } p_t;
  typedef struct { bit [69:0] w; logic s; } w_t;
  class C;
    p_t d[];
    w_t q[$];
    p_t ca[2];
    real cr[2];
  endclass
  p_t arr[3];
  p_t one[1];
  p_t back[3];
  w_t big[1000];
  real r2[2] = '{1.5, -2.25};
  shortreal s2[3] = '{0.5, 1.0, 2.0};
  p_t d[];
  p_t q[$];
  p_t bq[$:3];
  w_t wd[];
  real rq[$];
  real rd[];
  p_t dd[][];
  p_t qd[$][];
  shortreal sq[$];
  C h;
  function automatic string img(p_t x);
    return $sformatf("%0d,%0d,%b,%h", x.a, x.b, x.l, x.pk);
  endfunction
  function automatic string imgs(p_t x[$]);
    string text;
    foreach (x[k]) text = {text, " ", img(x[k])};
    return text;
  endfunction
  function automatic int sum(p_t x[]);
    int total;
    foreach (x[k]) total += x[k].a;
    return total;
  endfunction
  function automatic real rsum(real x[$]);
    real total;
    foreach (x[k]) total += x[k];
    return total;
  endfunction
  task automatic local_copy();
    p_t ld[];
    w_t lq[$];
    p_t init[] = arr;
    ld = arr;
    lq = big;
    $display("local %0d %s | %0d %0d | %0d %s", ld.size(), img(ld[2]), lq.size(),
             lq[999].w == big[999].w, init.size(), img(init[0]));
  endtask
  initial begin
    arr[0].a = 1; arr[0].b = -2; arr[0].l = 6'b10x1z0; arr[0].pk = 8'h5a;
    arr[1].a = -7; arr[1].pk.hi = 4'hf;
    arr[2].b = 8'sd100; arr[2].l = 6'd63;
    d = new[5];
    d = arr;
    q.push_back(arr[2]);
    q = arr;
    bq = arr;
    $display("d %0d%s", d.size(), imgs(d));
    $display("q %0d%s", q.size(), imgs(q));
    $display("bq %0d%s", bq.size(), imgs(bq));
    arr[0].a = 99;
    $display("independent %0d %0d %0d", d[0].a, q[0].a, arr[0].a);
    one[0].b = 5;
    q = one;
    $display("one %0d %0d", q.size(), q[0].b);
    foreach (big[i]) begin
      big[i].w = {i[31:0], 38'h3f_0000_0001};
      big[i].s = i[0];
    end
    big[500].s = 1'bx;
    wd = big;
    $display("big %0d %0d %0d %0d %b %b", wd.size(), wd[0].w == big[0].w, wd[999].w == big[999].w,
             wd[500].w[69:38], wd[500].s, wd[999].s);
    h = new;
    h.d = arr;
    h.q = big;
    $display("class %0d %s %0d %0d", h.d.size(), img(h.d[1]), h.q.size(), h.q[3].w[69:38]);
    h.ca[1].a = 4; h.cr[1] = 2.5;
    d = h.ca;
    rq = h.cr;
    $display("class source %0d %s %p", d.size(), img(d[1]), rq);
    $display("argument %0d %0.2f", sum(arr), rsum(r2));
    dd = new[2];
    dd[1] = arr;
    qd.push_back(one);
    qd.push_back(arr);
    $display("nested %0d %0d %0d %0d %0d", dd[1].size(), dd[1][1].a, qd.size(), qd[0].size(),
             qd[1][2].b);
    d = arr;
    local_copy();
    d[1].b = 3;
    back = d;
    $display("back %s %s %s", img(back[0]), img(back[1]), img(back[2]));
    rq = r2;
    rd = new[4];
    rd = r2;
    sq = s2;
    $display("real %p %p %0d %p", rq, rd, rd.size(), sq);
    r2[0] = 0.0;
    $display("real independent %0.2f %0.2f", rq[0], rd[0]);
    $finish;
  end
endmodule
