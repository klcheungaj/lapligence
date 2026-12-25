// Queue, dynamic and associative members below cells of member arrays of
// subroutine records and record formals, used in place: (a) automatic and
// static locals, a function result, `ref`, `inout` and `input` record formals
// bound to a class property and a module record, foreach over the member
// array, a class property assigned a function result; (b) dynamic,
// associative, string, record and byte queue members and a queue in a nested
// record of a class property and a subroutine record; (c) 100,000-cell member
// arrays, every cell written and read at run-time indices.
`timescale 1ns/1ns
typedef struct { int q[$]; int v; } e_t;
typedef struct { e_t big[20]; int n; } m_t;
class holder_c;
  m_t m;
endclass
typedef struct { int k; string s; } k_kv_t;
typedef struct { int q[$]; } k_in_t;
typedef struct { int d[]; int aa[string]; k_in_t inner; string sq[$]; k_kv_t rq[$]; byte b[$]; } k_e_t;
typedef struct { k_e_t big[20]; int n; } k_m_t;
class k_holder_c;
  k_m_t m;
endclass
typedef struct { int q[$]; int v; } s_e_t;
typedef struct { s_e_t big[100000]; int n; } s_m_t;
class s_holder_c; s_m_t m; endclass
module tb;
  holder_c h;
  m_t mv;
  int k, x;
  task automatic reset(); m_t z; h = new; mv = z; endtask
  task automatic t_auto(); m_t r; r.big[3].q.push_back(1); r.big[3].q.push_back(2); x = r.big[3].q.pop_front(); $display("a1 %0d %p", x, r.big[3].q); endtask
  task static t_static(); m_t r; r.big[4].q.push_back(k); $display("a2 %p", r.big[4].q); endtask
  function automatic m_t mk(int n); for (int i = 0; i < n; i++) mk.big[i].q.push_back(i * 10); endfunction
  task automatic t_ref(ref m_t r, input int i); r.big[i].q.push_back(i); r.big[i].q.push_back(r.big[i].q.size()); endtask
  task automatic t_inout(inout m_t r); r.big[5].q = '{5, 6}; endtask
  function automatic int f_in(input m_t r); return r.big[2].q.size() + r.big[2].q[0]; endfunction
  task automatic t_loop(); m_t r; foreach (r.big[i]) r.big[i].q.push_back(i); x = 0; foreach (r.big[i]) x += r.big[i].q.sum(); $display("a8 %0d", x); endtask
  k_holder_c k_h;
  int k_i, k_j, k_x;
  k_kv_t k_kv;
  task automatic k_reset(); k_h = new; endtask
  task automatic k_sub(); k_m_t r; r.big[7].aa["x"] = 3; r.big[7].aa["y"] = 4; $display("b10 %0d %0d", r.big[7].aa.num(), r.big[7].aa["y"]); endtask
  s_holder_c s_h;
  int s_s;
  task automatic s_ta(); s_m_t r; for (int i = 0; i < 100000; i += 997) r.big[i].q.push_back(i); s_s = 0; foreach (r.big[i]) s_s += r.big[i].q.size(); $display("c2 %0d %p", s_s, r.big[99701].q); endtask
  initial begin
    reset(); t_auto();
    reset(); k = 3; t_static(); k = 4; t_static();
    reset(); mv = mk(3); $display("a3 %p %p", mv.big[0].q, mv.big[2].q);
    reset(); t_ref(h.m, 7); $display("a4 %p", h.m.big[7].q);
    reset(); t_ref(mv, 8); $display("a5 %p", mv.big[8].q);
    reset(); t_inout(mv); $display("a6 %p", mv.big[5].q);
    reset(); mv.big[2].q.push_back(40); $display("a7 %0d", f_in(mv));
    reset(); t_loop();
    reset(); h.m = mk(2); h.m.big[1].q.push_back(3); $display("a9 %p", h.m.big[1].q);
    k_reset(); k_h.m.big[19].d = new[3]; k_h.m.big[19].d[1] = 5; $display("b1 %p", k_h.m.big[19].d);
    k_reset(); k_h.m.big[1].aa["a"] = 1; k_h.m.big[1].aa["b"] = 2; $display("b2 %0d %0d", k_h.m.big[1].aa.num(), k_h.m.big[1].aa["b"]);
    k_reset(); k_h.m.big[12].inner.q.push_back(6); k_h.m.big[12].inner.q.push_back(7); $display("b3 %p", k_h.m.big[12].inner.q);
    k_reset(); k_h.m.big[6].sq.push_back("ab"); k_h.m.big[6].sq.push_front("cd"); $display("b4 %p %s", k_h.m.big[6].sq, k_h.m.big[6].sq[1]);
    k_reset(); k_kv.k = 3; k_kv.s = "z"; k_h.m.big[8].rq.push_back(k_kv); k_h.m.big[8].rq[0].k = 4; $display("b5 %0d %s %0d", k_h.m.big[8].rq[0].k, k_h.m.big[8].rq[0].s, k_h.m.big[8].rq.size());
    k_reset(); k_i = 2; k_j = 3; k_h.m.big[k_i*5+k_j].b.push_back(8'h41); k_h.m.big[k_i*5+k_j].b.push_back(8'h42); $display("b6 %p %0d", k_h.m.big[13].b, k_h.m.big[k_i*5+k_j].b.size());
    k_reset(); k_h.m.big[0].d = '{1, 2}; k_h.m.big[1].d = k_h.m.big[0].d; k_h.m.big[0].d[0] = 9; $display("b7 %p %p", k_h.m.big[0].d, k_h.m.big[1].d);
    k_reset(); k_h.m.big[0].aa["k"] = 1; if (k_h.m.big[0].aa.exists("k")) $display("b8 exists"); k_h.m.big[0].aa.delete("k"); $display("b8 %0d", k_h.m.big[0].aa.num());
    k_reset(); foreach (k_h.m.big[7].aa[key]) $display("b9 %s", key); k_h.m.big[7].aa["m"] = 1; foreach (k_h.m.big[7].aa[key]) $display("b9 %s", key);
    k_reset(); k_sub();
    s_h = new;
    for (int i = 0; i < 100000; i++) s_h.m.big[i].q.push_back(i);
    s_s = 0; for (int i = 0; i < 100000; i++) s_s += s_h.m.big[i].q[0]; 
    $display("c1 %0d %0d %p", s_s, s_h.m.big[99999].q.size(), s_h.m.big[12345].q);
    s_ta();
    $finish;
  end
endmodule
