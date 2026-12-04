// randfeed: inline constraints (18.7) in a constructor, a static method and
// fork branches of a task and a class method: a joined branch reads the
// task's ref formal, a branch-local automatic and the method's object
// property; a detached branch reads a fork-local automatic. Every
// constraint has a single solution.
class item_c;
  rand bit [7:0] v, w;
  static function int make(int k);
    item_c o = new;
    if (!o.randomize() with { v == k; }) return -1;
    return o.v;
  endfunction
  function new(int seed = 0);
    if (seed > 0) void'(this.randomize() with { v == seed; w == seed + 1; });
  endfunction
endclass

class runner_c;
  int base = 3;
  task automatic go(ref int r, input int a);
    item_c o = new;
    fork
      begin
        automatic int inner = a * 2;
        #1;
        if (!o.randomize() with { v == r + base; w == inner; }) $display("go failed");
        $display("join branch v=%0d w=%0d", o.v, o.w);
      end
    join
    fork
      automatic int c = a + 5;
      begin
        automatic item_c p = new;
        #2;
        if (!p.randomize() with { v == c; w == base; }) $display("none failed");
        $display("join_none branch v=%0d w=%0d", p.v, p.w);
      end
    join_none
    #3;
  endtask
endclass

module tb;
  task automatic t(ref int r, input int a);
    item_c o = new;
    fork
      begin
        #1;
        if (!o.randomize() with { v == r; w == a; }) $display("t failed");
        $display("task fork v=%0d w=%0d", o.v, o.w);
      end
    join
  endtask
  initial begin
    automatic int x = 11;
    automatic runner_c rn = new;
    automatic item_c s = new(7);
    $display("ctor v=%0d w=%0d", s.v, s.w);
    $display("static %0d", item_c::make(9));
    t(x, 12);
    rn.go(x, 4);
    #10 $finish;
  end
endmodule
