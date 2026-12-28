// `&&`, `||` and `->` whose right operand has effects (a function that
// counts its calls, a system function, a queue method), with left operands
// of 1 and 4 bits that are 0, 1, X and Z: the right operand runs only when
// the left one does not decide the result, and an X or Z left operand
// still runs it. The results are printed, stored into 4-state and
// two-state variables and tested by conditions; calls, system functions
// and queue methods also lead comparisons and sums. The expected output is
// the IEEE 1800-2009 result (see readme.md).
module tb;
  logic v;
  logic [3:0] w;
  logic r;
  bit b;
  int t;
  int count;
  int q[$];
  logic [3:0] vals[4];
  logic [3:0] wide_vals[5];

  function automatic int bump(input int by);
    count = count + by;
    return count;
  endfunction

  function automatic logic unknown(input int by);
    count = count + by;
    return 1'bx;
  endfunction

  task automatic show(input string what, input int step);
    $display("%s %0d v=%b w=%b r=%b b=%b count=%0d", what, step, v, w, r, b, count);
  endtask

  initial begin
    vals[0] = 4'b0000;
    vals[1] = 4'b0001;
    vals[2] = 4'b000x;
    vals[3] = 4'b000z;
    wide_vals[0] = 4'b0000;
    wide_vals[1] = 4'b00x0;
    wide_vals[2] = 4'b0100;
    wide_vals[3] = 4'bz000;
    wide_vals[4] = 4'b1x00;
    t = 2;
    count = 0;
    w = 4'b0000;
    for (int i = 0; i < 4; i++) begin
      v = vals[i][0];
      r = v && (bump(1) > t);
      show("and", i);
      r = v || (bump(1) > t);
      show("or", i);
      r = v -> (bump(1) > t);
      show("impl", i);
      b = v && (bump(1) >= t);
      show("and-bit", i);
      b = v || unknown(1);
      show("or-bit", i);
      r = v && unknown(1);
      show("and-x", i);
      if (v && ($urandom_range(3, 3) >= t)) $display("if-and %0d taken", i);
      else $display("if-and %0d not taken", i);
      if (v || (bump(1) == 100)) $display("if-or %0d taken count=%0d", i, count);
      else $display("if-or %0d not taken count=%0d", i, count);
      if (!v && (q.size() == 0) && (bump(1) > 0)) $display("if-chain %0d taken count=%0d", i, count);
      else $display("if-chain %0d not taken count=%0d", i, count);
    end
    for (int i = 0; i < 5; i++) begin
      w = wide_vals[i];
      r = w && (bump(1) > t);
      show("wand", i);
      r = w || (bump(1) > t);
      show("wor", i);
      r = (w && (bump(1) > 1)) || (w[2] && (bump(10) > 0));
      show("nested", i);
      r = (bump(1) + 3 > t) && w;
      show("call-first", i);
    end
    q.push_back(5);
    v = 1'b1;
    r = q.size() < 2 && (bump(1) > 0);
    show("size", 1);
    q.push_back(6);
    r = q.size() < 2 && (bump(1) > 0);
    show("size", 2);
    r = (bump(2) + 1 > t) && (q.size() == 2);
    show("sum", 1);
    r = ($urandom_range(5, 5) == 5) && v;
    show("range", 1);
    $finish;
  end
endmodule
