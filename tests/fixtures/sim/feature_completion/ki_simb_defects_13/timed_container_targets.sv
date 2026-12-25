// A whole queue, dynamic or associative array as the target of a blocking
// assignment with an intra-assignment delay or event control: the value is
// evaluated when the statement runs and replaces the array when the control
// has passed (SV 9.4.5). Module, automatic, class-property, record-member
// and interface arrays. `-D NBA` adds event-controlled nonblocking writes.
`timescale 1ns/1ns
interface ifc;
  int q[$];
endinterface
module tb;
  typedef struct { int q2[$]; int n; } r_t;
  class c;
    int cq[$];
    string cs[int];
  endclass
  int q[$], q0[$];
  int d[];
  int a[string];
  int x;
  r_t mr;
  c h, h2;
  event ev;
  ifc i0();
  virtual ifc vi;

  task automatic ta();
    int lq[$];
    r_t s;
    lq = #1 '{x, 2};
    s.q2 = #1 '{x, lq[0]};
    $display("automatic %p %p %0t", lq, s.q2, $time);
  endtask

  task static ts();
    r_t s;
    s.q2 = #1 {q0, x};
    $display("static %p %0t", s.q2, $time);
  endtask

  initial begin
    x = 1;
    q = #1 '{x, 2};
    $display("delay %p %0t", q, $time);
    fork #1 x = 5; join_none
    q = #2 '{x};
    $display("issue %p x=%0d %0t", q, x, $time);
    d = #1 '{2, 3};
    a["y"] = 1;
    a = #1 '{"x": 4};
    $display("dyn %p assoc %p %0t", d, a, $time);
    q0 = '{9};
    fork #1 q0[0] = 10; join_none
    q = #2 q0;
    $display("copy %p %p %0t", q, q0, $time);
    fork #1 ->ev; join_none
    q = @(ev) '{6};
    $display("event %p %0t", q, $time);
    fork begin #1 ->ev; #1 ->ev; end join_none
    d = repeat (2) @(ev) '{7, 8};
    $display("repeat %p %0t", d, $time);
    ta();
    ts();
    mr.q2 = #1 '{x, 3};
    $display("member %p %0t", mr.q2, $time);
    h = new;
    h.cq = #1 '{8};
    h2 = h;
    fork #1 h = new; join_none
    h.cq = #2 '{9};
    h.cs = #1 '{1: "one"};
    $display("handle %p %p %p %0t", h.cq, h2.cq, h.cs, $time);
    i0.q = #1 '{10};
    vi = i0;
    vi.q = #1 '{11, x};
    $display("interface %p %0t", i0.q, $time);
  end

`ifdef NBA
  int y = 5;
  initial begin
    #21;
    fork #1 ->ev; join_none
    q <= @(ev) '{y, 12};
    y <= #1 6;
    #2 $display("nba event %p %0t", q, $time);
    fork begin #1 ->ev; #2 ->ev; end join_none
    q <= repeat (2) @(ev) '{y};
    #2 $display("nba repeat before %p", q);
    #2 $display("nba repeat %p %0t", q, $time);
    fork #1 ->ev; join_none
    a <= @(ev) '{"z": 13};
    mr.q2 <= @(ev) '{14};
    #2 $display("nba assoc %p member %p %0t", a, mr.q2, $time);
  end
`endif
endmodule
