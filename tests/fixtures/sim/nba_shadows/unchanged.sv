// A nonblocking update that leaves its variable or array cell as it is is no
// update event: when a later update of the same batch changes the target,
// the target is first written there, after the updates issued in between,
// so their waiters run first. One case per kind of update: a whole variable
// of at most 64 bits, a wider one, a part select, a cell of an array with
// another cell of it updated between, a part of a cell, a wide cell, a
// variable updated in two turns of its procedure before the NBA region, two
// such changes in the reverse order of their unchanged first updates, and a
// variable holding x. The enable is set at run time, so no compiler can
// tell that the later update always happens. The waiters are declared
// against the order of the changes; they skip time 0.
`timescale 1ns / 1ns
module tb;
  logic [8:0] ck = 9'd0;
  logic en = 1'b0, s = 1'b0;
  logic a = 1'b0, b = 1'b0, d = 1'b0;
  logic p = 1'b0, q = 1'b0, r1 = 1'b0, r2 = 1'b0, t = 1'b0, u = 1'b0, y = 1'b0;
  logic z;
  logic [71:0] x = '0;
  logic [7:0] v = 8'h00;
  logic [3:0] n [0:3] = '{default: 4'd0};
  logic [3:0] c [0:3] = '{default: 4'd0};
  logic [71:0] w [0:3] = '{default: '0};

  always @(posedge ck[0]) begin a <= a; b <= ~b; if (en) a <= ~a; end
  always @(posedge ck[1]) begin x <= x; y <= ~y; if (en) x <= ~x; end
  always @(posedge ck[2]) begin v[3:0] <= v[3:0]; d <= ~d; if (en) v[7:4] <= v[7:4] + 4'd1; end
  always @(posedge ck[3]) begin n[1] <= n[1]; n[2] <= n[2] + 4'd1; if (en) n[1] <= n[1] + 4'd3; end
  always @(posedge ck[4]) begin c[1][1:0] <= c[1][1:0]; c[2] <= c[2] + 4'd1; if (en) c[1][3] <= 1'b1; end
  always @(posedge ck[5]) begin w[1] <= w[1]; w[2] <= ~w[2]; if (en) w[1] <= ~w[1]; end
  always @(posedge ck[6] or posedge s) begin p <= p ^ s; if (!s) q <= ~q; end
  always @(posedge ck[7]) begin
    r1 <= r1;
    r2 <= r2;
    t <= ~t;
    if (en) begin
      r2 <= ~r2;
      r1 <= ~r1;
    end
  end
  always @(posedge ck[8]) begin z <= z; u <= ~u; if (en) z <= 1'b0; end

  always @(a) if ($time != 0) $display("%0t a=%b", $time, a);
  always @(b) if ($time != 0) $display("%0t b=%b", $time, b);
  always @(x) if ($time != 0) $display("%0t x=%h", $time, x);
  always @(y) if ($time != 0) $display("%0t y=%b", $time, y);
  always @(v) if ($time != 0) $display("%0t v=%h", $time, v);
  always @(d) if ($time != 0) $display("%0t d=%b", $time, d);
  always @(n[1]) if ($time != 0) $display("%0t n1=%h", $time, n[1]);
  always @(n[2]) if ($time != 0) $display("%0t n2=%h", $time, n[2]);
  always @(c[1]) if ($time != 0) $display("%0t c1=%h", $time, c[1]);
  always @(c[2]) if ($time != 0) $display("%0t c2=%h", $time, c[2]);
  always @(w[1]) if ($time != 0) $display("%0t w1=%h", $time, w[1]);
  always @(w[2]) if ($time != 0) $display("%0t w2=%h", $time, w[2]);
  always @(p) if ($time != 0) $display("%0t p=%b", $time, p);
  always @(q) if ($time != 0) $display("%0t q=%b", $time, q);
  always @(r1) if ($time != 0) $display("%0t r1=%b", $time, r1);
  always @(r2) if ($time != 0) $display("%0t r2=%b", $time, r2);
  always @(t) if ($time != 0) $display("%0t t=%b", $time, t);
  always @(z) if ($time != 0) $display("%0t z=%b", $time, z);
  always @(u) if ($time != 0) $display("%0t u=%b", $time, u);

  initial begin
    #5 en = 1'b1;
    #5 ck[0] = 1'b1;
    #10 ck[1] = 1'b1;
    #10 ck[2] = 1'b1;
    #10 ck[3] = 1'b1;
    #10 ck[4] = 1'b1;
    #10 ck[5] = 1'b1;
    #10 ck[6] = 1'b1;
    #0 s = 1'b1;
    #10 ck[7] = 1'b1;
    #10 ck[8] = 1'b1;
    #10 $finish;
  end
endmodule
