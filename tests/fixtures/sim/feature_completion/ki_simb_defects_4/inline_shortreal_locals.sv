// Inline constraints (IEEE 1800-2009 18.7) reading the caller's shortreal
// variables: a process local, elements of a process's automatic shortreal
// fixed array, an input shortreal formal of a function and a task local.
// 16777217.0 is not a shortreal value: a shortreal holds 16777216.0 (6.12:
// IEEE 754 single precision), so int'(s) is 16777216 (a real would give
// 16777217). Array elements are read through $shortrealtobits (20.5), whose
// operand needs no conversion in a constraint. Every constraint has a
// single solution. See readme.md.
`timescale 1ns/1ps
class pick_c;
  rand bit [7:0] a, b, c;
  function void show(string tag);
    $display("%s a=%0d b=%0d c=%0d", tag, a, b, c);
  endfunction
endclass

module tb;
  function automatic void run_function(input shortreal fs);
    pick_c p = new;
    if (!p.randomize() with {
      a == int'(fs) - 16777200; b == $shortrealtobits(fs) - 32'h4b7fffe0; c == 1;
    }) $display("function failed");
    p.show("function");
  endfunction

  task automatic run_task();
    pick_c p = new;
    shortreal ts = 2.75;
    #1;
    if (!p.randomize() with {
      a == int'(ts); b == $shortrealtobits(ts) - 32'h402fffd0; c == 2;
    }) $display("task failed");
    p.show("task");
  endtask

  initial begin
    automatic pick_c p = new;
    automatic shortreal s = 16777217.0;
    automatic shortreal sa[2] = '{0.5, 16777217.0};
    if (!p.randomize() with {
      a == int'(s) - 16777200;
      b == $shortrealtobits(sa[1]) - 32'h4b7fffe0;
      c == $shortrealtobits(sa[0]) - 32'h3effffd0;
    }) $display("process failed");
    p.show("process");
    run_function(16777217.0);
    run_task();
    $finish;
  end
endmodule
