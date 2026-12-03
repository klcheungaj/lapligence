// Many randomize() call sites of several classes (IEEE 1800-2009 18.6.1,
// 18.6.2, 18.5.2, 18.8, 18.9, 18.11): processes, a module instantiated
// three times, class methods, a base-class handle that holds a derived
// object, variable lists and `null`. Every line prints relations that
// every legal solution satisfies, fully determined values or hook counts,
// so the output does not depend on the random values drawn.
`timescale 1ns/1ps
class pkt;
  rand bit [7:0] addr;
  rand bit [3:0] len;
  bit [7:0] limit = 200;
  int pre_n, post_n;
  constraint range_c { addr < limit; len inside {[1:8]}; }
  constraint align_c { addr[1:0] == 2'b00; }
  function void pre_randomize(); pre_n++; endfunction
  function void post_randomize(); post_n++; endfunction
  virtual function bit ok();
    return addr < limit && len >= 1 && len <= 8 && addr[1:0] == 2'b00;
  endfunction
endclass

class long_pkt extends pkt;
  rand bit [3:0] tag;
  // Replaces the inherited block of the same name (18.5.2).
  constraint range_c { addr >= 100; addr < limit; len inside {[9:12]}; }
  constraint tag_c { tag == len + 4'd1; }
  virtual function bit ok();
    return addr >= 100 && addr < limit && len >= 9 && len <= 12 && addr[1:0] == 2'b00
           && tag == len + 4'd1;
  endfunction
endclass

class cfg;
  rand bit [5:0] a, b;
  constraint c { a == 6'd17; b == a + 6'd3; }
endclass

class bag;
  rand bit [3:0] v[];
  rand bit [2:0] n;
  constraint c { n inside {[2:5]}; v.size() == int'(n); foreach (v[i]) v[i] == i + int'(n); }
  function bit ok();
    if (n < 2 || n > 5 || v.size() != int'(n)) return 0;
    foreach (v[i]) if (v[i] != i + int'(n)) return 0;
    return 1;
  endfunction
endclass

// Randomizes its items from methods, like a sequence.
class seq;
  pkt p = new;
  long_pkt lp = new;
  int bad;
  function void body(int count);
    pkt h = lp;
    repeat (count) begin if (!p.randomize()) bad++; if (!p.ok()) bad++; end
    repeat (count) begin if (!lp.randomize()) bad++; if (!lp.ok()) bad++; end
    repeat (count) begin if (!h.randomize()) bad++; if (!h.ok()) bad++; end
  endfunction
endclass

module agent;
  pkt p = new;
  int bad;
  initial repeat (3) begin
    if (!p.randomize()) bad++;
    if (!p.ok()) bad++;
  end
endmodule

module tb;
  pkt p = new;
  long_pkt lp = new;
  pkt base_h;
  cfg c = new;
  bag g = new;
  seq s = new;
  int bad, ok;
  agent a0(), a1(), a2();
  initial begin
    #1;
    repeat (5) begin if (!p.randomize()) bad++; if (!p.ok()) bad++; end
    if (!p.randomize()) bad++;
    if (!p.ok()) bad++;
    $display("p: bad=%0d pre=%0d post=%0d", bad, p.pre_n, p.post_n);
    base_h = lp;
    repeat (4) begin if (!base_h.randomize()) bad++; if (!lp.ok()) bad++; end
    repeat (2) begin if (!lp.randomize()) bad++; if (!lp.ok()) bad++; end
    $display("lp: bad=%0d pre=%0d post=%0d", bad, lp.pre_n, lp.post_n);
    ok = c.randomize();
    $display("cfg: ok=%0d a=%0d b=%0d", ok, c.a, c.b);
    c.a = 5;
    ok = c.randomize(b);
    $display("cfg list: ok=%0d a=%0d b=%0d", ok, c.a, c.b);
    ok = c.randomize(a, b);
    $display("cfg both: ok=%0d a=%0d b=%0d", ok, c.a, c.b);
    ok = c.randomize(null);
    $display("cfg null: ok=%0d", ok);
    c.b = 1;
    ok = c.randomize(null);
    $display("cfg null after change: ok=%0d", ok);
    repeat (3) begin if (!g.randomize()) bad++; if (!g.ok()) bad++; end
    $display("bag: bad=%0d", bad);
    p.len.rand_mode(0);
    p.len = 4'd3;
    repeat (3) begin if (!p.randomize()) bad++; if (!p.ok() || p.len != 3) bad++; end
    $display("rand_mode: bad=%0d len=%0d", bad, p.len);
    p.len.rand_mode(1);
    p.align_c.constraint_mode(0);
    p.limit = 8'd2;
    repeat (3) begin if (!p.randomize()) bad++; if (p.addr >= 2) bad++; end
    $display("constraint_mode: bad=%0d pre=%0d post=%0d", bad, p.pre_n, p.post_n);
    s.body(4);
    $display("seq: bad=%0d pre=%0d/%0d post=%0d/%0d", s.bad, s.p.pre_n, s.lp.pre_n,
             s.p.post_n, s.lp.post_n);
    $display("agents: bad=%0d %0d %0d pre=%0d %0d %0d", a0.bad, a1.bad, a2.bad,
             a0.p.pre_n, a1.p.pre_n, a2.p.pre_n);
    $finish;
  end
endmodule
