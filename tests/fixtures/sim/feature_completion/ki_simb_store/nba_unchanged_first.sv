`timescale 1ns/1ps
// Nonblocking updates of single-writer variables, a part of a vector and
// array cells whose first update in a time step leaves the target as it is
// and a later one changes it: the update event follows the updates issued in
// between, so their waiters run first. Also an update undone by a later one
// (no event), one that changes the target from its first update, two such
// late changes in the reverse order of their first updates, and a process
// that runs twice in one time step with an NBA region in between.
module tb;
  logic clk = 0;
  logic [3:0] cyc = 0;
  logic a = 0, b = 0, c = 0, d = 0, e = 0;
  logic [7:0] v = 0;
  logic [7:0] m [0:3] = '{default: 0};
  logic p = 0, q = 0, r = 0, s = 0, x = 0, y = 0;

  always @(posedge clk) begin
    cyc <= cyc + 4'd1;
    a <= a;
    b <= ~b;
    if (cyc[0]) a <= ~a;
    v[3:0] <= v[3:0];
    d <= ~d;
    if (cyc[1]) v[7:4] <= v[7:4] + 4'd1;
    m[1] <= m[1];
    e <= ~e;
    if (cyc[0]) m[1] <= m[1] + 8'd3;
    c <= ~c;
    if (cyc[0]) c <= c;
    p <= p;
    q <= q;
    r <= ~r;
    if (cyc[0]) begin
      q <= ~q;
      p <= ~p;
    end
    s <= cyc[0];
  end

  always @(posedge clk or posedge s) begin
    x <= x;
    if (s) x <= ~x;
    y <= ~y;
  end

  always @(a) $display("%0t a=%b", $time, a);
  always @(b) $display("%0t b=%b", $time, b);
  always @(c) $display("%0t c=%b", $time, c);
  always @(d) $display("%0t d=%b", $time, d);
  always @(e) $display("%0t e=%b", $time, e);
  always @(v) $display("%0t v=%h", $time, v);
  always @(m[1]) $display("%0t m1=%h", $time, m[1]);
  always @(p) $display("%0t p=%b", $time, p);
  always @(q) $display("%0t q=%b", $time, q);
  always @(r) $display("%0t r=%b", $time, r);
  always @(x) $display("%0t x=%b", $time, x);
  always @(y) $display("%0t y=%b", $time, y);

  initial begin
    repeat (8) begin
      #5 clk = 1'b1;
      #5 clk = 1'b0;
    end
    $finish;
  end
endmodule
