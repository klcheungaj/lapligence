`timescale 1ns/1ns
module tb;
  typedef int aa_t[int];
  typedef aa_t fa_t[2];
  int v[][2][3][int];
  int w[int][2][string];
  fa_t vq[$];
  fa_t t;
  function automatic fa_t make(int base);
    fa_t r;
    r[0][base] = base;
    r[1][base + 1] = base + 1;
    return r;
  endfunction
  function automatic int count(fa_t x);
    return x[0].num() + x[1].num();
  endfunction
  task automatic bump(ref int a[int]);
    a[100] = 1;
  endtask
  initial begin
    v = new[1];
    v[0][1][2][5] = 52;
    v = new[2](v);
    v[1] = v[0];
    v[1][1][2][6] = 62;
    $display("a %0d %0d %0d %0d", v.size(), v[0][1][2].num(), v[1][1][2].num(), v[1][0][0].num());
    w[1][0]["x"] = 3; w[1][1]["y"] = 4; w[1][1]["z"] = 5;
    w[2] = w[1];
    w[2][1].delete("y");
    $display("b %0d %0d %0d %0d", w[1][1].num(), w[2][1].num(), w[2][0]["x"], w[2][1]["z"]);
    t = make(10);
    vq.push_back(t);
    vq.push_back(make(20));
    vq[0] = make(30);
    $display("c %0d %0d %0d %0d", vq[0][0][30], vq[1][1][21], count(vq[1]), count(make(1)));
    bump(vq[1][0]);
    $display("d %0d %0d", vq[1][0].num(), vq[1][0][100]);
    $finish;
  end
endmodule
