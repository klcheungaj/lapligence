// A randomize() whose post_randomize() randomizes another object of the
// same class (IEEE 1800-2009 18.6.1, 18.6.2): the shared feed function of
// the class reaches itself through the hook, from a process and from a
// class method. Every line prints hook counts and counts of results that
// break a constraint, so it holds for every legal draw.
`timescale 1ns/1ps
class node;
  rand bit [7:0] v;
  rand bit [7:0] w;
  constraint c { v < 8'd100; w == v + 8'd1; }
  node child;
  int level;
  int pre_n, post_n;
  function void pre_randomize();
    pre_n++;
  endfunction
  function void post_randomize();
    post_n++;
    if (child != null && !child.randomize()) $display("level %0d failed", child.level);
  endfunction
  function bit ok();
    return v < 8'd100 && w == v + 8'd1;
  endfunction
endclass

class holder;
  node n;
  function int fill(int times);
    int fails;
    repeat (times) if (!n.randomize()) fails++;
    return fails;
  endfunction
endclass

module tb;
  node root, n;
  holder h;
  int bad, fails;

  task automatic report(string when);
    n = root;
    while (n != null) begin
      if (!n.ok()) bad++;
      $display("%s level %0d: pre=%0d post=%0d", when, n.level, n.pre_n, n.post_n);
      n = n.child;
    end
  endtask

  initial begin
    root = new;
    n = root;
    for (int i = 1; i <= 4; i++) begin
      n.child = new;
      n.child.level = i;
      n = n.child;
    end
    for (int k = 0; k < 3; k++) if (!root.randomize()) fails++;
    report("root");
    h = new;
    h.n = root.child.child;
    fails += h.fill(2);
    report("fill");
    $display("fails=%0d bad=%0d", fails, bad);
    $finish;
  end
endmodule
