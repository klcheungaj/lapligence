// Queue members below cells of a 20-cell member array of a class record
// property, which the property holds in one item of its value, used in place:
// (a) the forms of the report: push, read, run-time cell index, element
// write, whole assignment, pop, delete, sum, foreach, condition, a module
// record and insert; (b) loop headers, case, calls (function result, output,
// inout and input formals), conditional operators, two members of one
// statement, a method through `this`, set membership, reductions, ordering
// and locator methods, equality, pops in one expression, `$` selects, slices,
// streaming, increments and `$sformatf`; (c) delay controls, a timed
// assignment value, mutating loop headers, a deferred report, an immediate
// assertion, automatic initializers, `$size`, foreach writes, a task output,
// concatenation, a fork in a task and a do-while header.
`timescale 1ns/1ns
typedef struct { int q[$]; int v; } e_t;
typedef struct { e_t big[20]; int n; } m_t;
typedef int iq_t[$];
class holder_c;
  m_t m;
  function void bump(); m.big[19].q.push_back(m.big[19].q.size()); this.m.big[18].q.push_back(1); endfunction
endclass
module tb;
  holder_c h;
  m_t loc;
  int k, x, y;
  logic [63:0] w;
  iq_t t;
  bit c;
  task automatic reset(); h = new; h.m.big[19].q.push_back(7); h.m.big[19].q.push_back(8); endtask
  function automatic int fsz(); return h.m.big[19].q.size(); endfunction
  function automatic void fout(output int o[$]); o = '{3, 4}; endfunction
  function automatic void fio(inout int o[$]); o.push_back(6); endfunction
  function automatic int fin(input int i[$]); return i.size(); endfunction
  function automatic iq_t g(); iq_t r; r = h.m.big[19].q; return r; endfunction
  task automatic tout(output int o[$]); #1 o = '{4}; endtask
  task automatic forked(); m_t r; r.big[1].q.push_back(1); fork r.big[1].q.push_back(2); join $display("c16 %p", r.big[1].q); endtask
  initial begin
    reset(); h.m.big[19].q.push_back(4); $display("a1 %p", h.m.big[19].q);
    reset(); x = h.m.big[19].q[1]; $display("a2 %0d %0d", x, h.m.big[19].q.size());
    reset(); k = 2; h.m.big[k].q.push_back(5); $display("a3 %0d %0d", h.m.big[2].q[0], h.m.big[k].q.size());
    reset(); h.m.big[19].q[0] = 9; $display("a4 %p", h.m.big[19].q);
    reset(); h.m.big[19].q = '{1, 2, 3}; $display("a5 %p", h.m.big[19].q);
    reset(); x = h.m.big[19].q.pop_front(); $display("a7 %0d %p", x, h.m.big[19].q);
    reset(); h.m.big[19].q.delete(); $display("a8 %0d", h.m.big[19].q.size());
    reset(); x = h.m.big[19].q.sum(); $display("a9 %0d", x);
    reset(); foreach (h.m.big[19].q[i]) $display("a10 %0d %0d", i, h.m.big[19].q[i]);
    reset(); if (h.m.big[19].q.size() == 2) $display("a11 yes");
    reset(); loc.big[4].q.push_back(1); $display("a12 %p", loc.big[4].q);
    reset(); h.m.big[19].q.insert(1, 3); $display("a13 %p", h.m.big[19].q);
    reset(); while (h.m.big[19].q.size() < 4) h.m.big[19].q.push_back(1); $display("b1 %p", h.m.big[19].q);
    reset(); for (int i = 0; i < h.m.big[19].q.size(); i++) x += h.m.big[19].q[i]; $display("b2 %0d", x);
    reset(); repeat (h.m.big[19].q.size()) h.m.big[19].q.push_back(0); $display("b3 %p", h.m.big[19].q);
    reset(); case (h.m.big[19].q[1]) 8: $display("b4 eight"); default: $display("b4 other"); endcase
    reset(); $display("b5 %0d", fsz());
    reset(); fout(h.m.big[19].q); $display("b7 %p", h.m.big[19].q);
    reset(); fio(h.m.big[19].q); $display("b8 %p", h.m.big[19].q);
    reset(); $display("b9 %0d", fin(h.m.big[19].q));
    reset(); c = 1; t = c ? h.m.big[19].q : t; $display("b11 %p", t);
    reset(); h.m.big[18].q = h.m.big[19].q; $display("b12 %p %p", h.m.big[18].q, h.m.big[19].q);
    reset(); h.m.big[19].q.push_back(h.m.big[19].q.size()); $display("b13 %p", h.m.big[19].q);
    reset(); foreach (h.m.big[i]) if (i < 3) h.m.big[i].q.push_back(i); $display("b14 %p %p", h.m.big[0].q, h.m.big[2].q);
    reset(); h.bump(); $display("b15 %p %p", h.m.big[19].q, h.m.big[18].q);
    reset(); if (8 inside {h.m.big[19].q}) $display("b16 in");
    reset(); x = h.m.big[19].q.sum() with (item * 2); $display("b17 %0d", x);
    reset(); h.m.big[19].q.reverse(); h.m.big[19].q.sort(); $display("b18 %p", h.m.big[19].q);
    reset(); t = h.m.big[19].q.find with (item > 7); $display("b19 %p", t);
    reset(); $display("b21 %0d", h.m.big[19].q == h.m.big[18].q);
    reset(); x = h.m.big[19].q.pop_back() + h.m.big[19].q.pop_back(); $display("b22 %0d %0d", x, h.m.big[19].q.size());
    reset(); h.m.big[19].q[$+1] = 3; $display("b23 %p", h.m.big[19].q);
    reset(); x = h.m.big[19].q[$]; y = h.m.big[19].q.size(); $display("b24 %0d %0d", x, y);
    reset(); t = h.m.big[19].q[0:1]; $display("b25 %p", t);
    reset(); w = {>>{h.m.big[19].q}}; $display("b26 %h", w);
    reset(); h.m.big[19].q[1]++; $display("b27 %p", h.m.big[19].q);
    reset(); k = 19; h.m.big[k].q.delete(0); $display("b28 %p", h.m.big[19].q);
    reset(); x = h.m.big[19].q.size() > 1 ? h.m.big[19].q[1] : 0; $display("b29 %0d", x);
    reset(); $display("b30 %s", $sformatf("%p", h.m.big[19].q));
    reset(); #1 h.m.big[19].q.push_back(1); $display("c2 %p", h.m.big[19].q);
    reset(); x = #1 h.m.big[19].q[1]; $display("c3 %0d", x);
    reset(); while (h.m.big[19].q.pop_front() != 8); $display("c4 %0d", h.m.big[19].q.size());
    reset(); for (; h.m.big[19].q.size() > 0; ) void'(h.m.big[19].q.pop_front()); $display("c5 %0d", h.m.big[19].q.size());
    reset(); $strobe("c6 %0d %0d", h.m.big[19].q.size(), h.m.big[19].q[2]); h.m.big[19].q.push_back(3); #1;
    reset(); assert (h.m.big[19].q.size() == 2) $display("c7 ok");
    reset(); t = g(); $display("c8 %p", t);
    reset(); begin automatic int y2 = h.m.big[19].q[1]; automatic iq_t z = h.m.big[19].q; $display("c9 %0d %p", y2, z); end
    reset(); $display("c10 %0d", $size(h.m.big[19].q));
    reset(); foreach (h.m.big[19].q[i]) h.m.big[19].q[i] = i; $display("c11 %p", h.m.big[19].q);
    reset(); tout(h.m.big[19].q); $display("c12 %p", h.m.big[19].q);
    reset(); k = 19; x = h.m.big[k].q[h.m.big[k].q.size() - 1]; $display("c14 %0d", x);
    reset(); t = {h.m.big[19].q, h.m.big[19].q}; $display("c15 %p", t);
    reset(); forked();
    reset(); x = 0; do x++; while (h.m.big[19].q[x] != 8); $display("c17 %0d", x);
    reset(); h.m.big[19].q.push_front(h.m.big[19].q.pop_back()); $display("c18 %p", h.m.big[19].q);
    $finish;
  end
endmodule
