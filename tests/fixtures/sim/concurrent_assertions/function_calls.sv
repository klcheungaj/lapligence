// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/function_calls.sv
// IEEE 1800-2009 16.6: function calls in every Boolean position of concurrent
// assertions (antecedent, consequent, sequence and repetition operands, local
// variable actuals, named sequence formals, `$past`, `disable iff` and
// `default disable iff`, cover, assume and expect), with nested calls, casts,
// static, package and class-scope functions and constant actuals. Each
// assertion records the times it fails (or a cover/expect its matches) and
// the lists print in a fixed order at the end. See readme.md.
`timescale 1ns/1ps
package pk;
  function automatic logic [7:0] inc(input logic [7:0] v);
    return v + 8'd1;
  endfunction
endpackage
class util;
  static function int twice(int v);
    return 2 * v;
  endfunction
endclass
module child(input logic clk, input logic rst, input logic [7:0] a);
  int q_dd[$];
  function automatic bit held(input logic r);
    return r === 1'b1;
  endfunction
  default disable iff (held(rst));
  c_dd : assert property (@(posedge clk) a != 8'd3) else q_dd.push_back($time);
endmodule
module tb;
  logic clk = 0;
  logic rst = 0;
  logic [7:0] a = 0, b = 0;
  logic [1:0] k = 1;
  int cyc = 0;
  int q_cons[$], q_ante[$], q_nest[$], q_static[$], q_class[$], q_const[$], q_seq[$];
  int q_rep[$], q_local[$], q_dis[$], q_past[$], q_cov[$], q_sarg[$], q_assume[$];
  int q_expect[$];
  function automatic logic [7:0] half(input logic [7:0] v, input logic [1:0] s);
    logic [8:0] t;
    t = {1'b0, v};
    case (s)
      2'd1: return t[8:1];
      default: return v;
    endcase
  endfunction
  function logic [7:0] dbl(input logic [7:0] v);
    return v << 1;
  endfunction
  function automatic bit is3(input logic [7:0] v);
    return v == 8'd3;
  endfunction
  function automatic bit held(input logic r);
    return r === 1'b1;
  endfunction
  sequence s_is3(x);
    is3(x);
  endsequence
  property p_lv;
    logic [7:0] lv;
    @(posedge clk) (1, lv = a) ##1 (pk::inc(lv) == a && a != 8'd5);
  endproperty
  child u_child(.clk(clk), .rst(rst), .a(a));
  p_cons : assert property (@(posedge clk) (k != 0) |-> (half(a, k) * 2 == a)) else q_cons.push_back($time);
  p_ante : assert property (@(posedge clk) is3(a) |-> b == 8'd30) else q_ante.push_back($time);
  p_nest : assert property (@(posedge clk) 32'(pk::inc(8'(half(a, 2'd1)))) == 32'(a / 2 + 1)) else q_nest.push_back($time);
  p_static : assert property (@(posedge clk) dbl(a) == 8'(a * 2)) else q_static.push_back($time);
  p_class : assert property (@(posedge clk) util::twice(int'(a)) == 2 * a) else q_class.push_back($time);
  p_const : assert property (@(posedge clk) half(8'd10, 2'd1) == 8'd5) else q_const.push_back($time);
  p_seq : assert property (@(posedge clk) is3(a) ##1 pk::inc(a) == 8'd5 |-> ##1 is3(8'(a - 3))) else q_seq.push_back($time);
  p_rep : assert property (@(posedge clk) is3(a)[*1] ##[1:2] (pk::inc(a) == 8'd6) |-> a == 8'd4) else q_rep.push_back($time);
  p_local : assert property (p_lv) else q_local.push_back($time);
  p_dis : assert property (@(posedge clk) disable iff (held(rst)) a != 8'd3) else q_dis.push_back($time);
  p_past : assert property (@(posedge clk) cyc > 1 |-> $past(pk::inc(a)) == a) else q_past.push_back($time);
  c_cov : cover property (@(posedge clk) is3(a)) q_cov.push_back($time);
  p_sarg : assert property (@(posedge clk) s_is3(a) ##1 1 |-> b == 8'd30) else q_sarg.push_back($time);
  m_assume : assume property (@(posedge clk) pk::inc(a) != 8'd0) else q_assume.push_back($time);
  task automatic show(input string name, input int q[$]);
    string line;
    line = name;
    foreach (q[i]) line = {line, $sformatf(" %0d", q[i])};
    $display("%s", line);
  endtask
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    a <= a + 8'd1;
    if (a == 8'd3) rst <= 1'b1;
    if (a == 8'd4) rst <= 1'b0;
  end
  initial begin
    expect (@(posedge clk) ##[1:9] is3(a)) q_expect.push_back($time);
    else q_expect.push_back(-1);
  end
  initial begin
    repeat (9) @(negedge clk);
    show("p_cons:", q_cons);
    show("p_ante:", q_ante);
    show("p_nest:", q_nest);
    show("p_static:", q_static);
    show("p_class:", q_class);
    show("p_const:", q_const);
    show("p_seq:", q_seq);
    show("p_rep:", q_rep);
    show("p_local:", q_local);
    show("p_dis:", q_dis);
    show("c_dd:", u_child.q_dd);
    show("p_past:", q_past);
    show("c_cov:", q_cov);
    show("p_sarg:", q_sarg);
    show("m_assume:", q_assume);
    show("expect:", q_expect);
    $finish;
  end
endmodule
