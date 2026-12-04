// Inline constraints (IEEE 1800-2009 18.7) reading the caller's two-state
// variables in place: bit, byte, int and longint locals of a process, an
// input bit formal and a ref int formal of a function, and locals of a task
// and a fork branch. Signed and unsigned values, one assigned from a value
// with x bits (stored as 0, 6.11.2); narrow signed values are cast to int
// so they are not zero-extended in the unsigned comparison (11.8.2). Every
// constraint has a single solution. See readme.md.
`timescale 1ns/1ps
class pick_c;
  rand bit [7:0] a, b, c, d;
  function void show(string tag);
    $display("%s a=%0d b=%0d c=%0d d=%0d", tag, a, b, c, d);
  endfunction
endclass

module tb;
  function automatic void run_function(input bit [3:0] fb, ref int ri);
    pick_c p = new;
    byte lb = -8'sd5;
    if (!p.randomize() with { a == fb; b == ri + 100; c == int'(lb) + 10; d == fb + 20; })
      $display("function failed");
    p.show("function");
  endfunction

  task automatic run_task(int k);
    pick_c p = new;
    shortint ls = -16'sd2;
    #1;
    fork
      begin
        bit [1:0] lb2 = 2'b11;
        if (!p.randomize() with { a == k; b == int'(ls) + 4; c == lb2; d == k * lb2; })
          $display("task failed");
        p.show("task branch");
      end
    join
  endtask

  initial begin
    automatic pick_c p = new;
    automatic bit [3:0] lim = 4'bx1x1;
    automatic int lo = -3;
    automatic longint big = 64'd200;
    automatic int r = 7;
    if (!p.randomize() with { a == lim; b == lo + 10; c == big - 1; d == (lo < 0); })
      $display("process failed");
    p.show("process");
    run_function(4'd9, r);
    run_task(6);
    $finish;
  end
endmodule
