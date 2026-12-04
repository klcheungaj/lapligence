// Inline-constraint randomize calls (IEEE 1800-2009 18.7) in a module body
// instantiated six times directly and four times in a generate loop: each
// copy's constraint reads its own instance's static variable and parameter
// and the caller's automatic, and reports through its own static. The
// copies share one generated feed body; every constraint has a single
// solution, and each copy runs at its own time. See readme.md.
`timescale 1ns/1ps
class pick_c;
  rand bit [7:0] a, b;
  constraint order { a <= b; }
endclass

module agent #(parameter int K = 1);
  int lim;
  int kv = K;
  int seen;
  task automatic run(int lo);
    pick_c p = new;
    if (!p.randomize() with { a == lim + lo; b == a + kv; }) $display("%m failed");
    seen = p.a * 1000 + p.b;
  endtask
  initial begin
    wait (lim != 0);
    #(lim / 10);
    run(lim / 10);
    $display("%m K=%0d lim=%0d seen=%0d", K, lim, seen);
  end
endmodule

module tb;
  agent a1();
  agent a2();
  agent a3();
  agent a4();
  agent a5();
  agent a6();
  for (genvar G = 0; G < 4; G++) begin : gen
    agent #(G + 2) u();
  end
  initial begin
    a1.lim = 10;
    a2.lim = 20;
    a3.lim = 30;
    a4.lim = 40;
    a5.lim = 50;
    a6.lim = 60;
    gen[0].u.lim = 70;
    gen[1].u.lim = 80;
    gen[2].u.lim = 90;
    gen[3].u.lim = 100;
    #20 $finish;
  end
endmodule
