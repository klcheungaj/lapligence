// simb-scopes: value-scope owners (strings, wide locals, class handles,
// queue element references, string arguments and results) in nested
// regions left by break, continue, return, named-block disable and a
// killed process, across suspension and calls.
`timescale 1ns/1ns
module tb;
  class Node;
    int v;
    string name;
    function new(int v);
      this.v = v;
      name = $sformatf("n%0d", v);
    endfunction
  endclass

  // A string and a wide local per iteration; the loop is left by break,
  // continue and an early return.
  function automatic string join_upto(input int n, input int stop);
    string acc;
    acc = "";
    for (int i = 0; i < n; i++) begin
      string piece;
      logic [99:0] wide;
      piece = $sformatf("%0d", i);
      wide = {50'(i), 50'(i + 1)};
      if (i == stop) break;
      if (i % 2 == 1) continue;
      acc = {acc, piece, ":", $sformatf("%0h", wide[59:40]), " "};
      if (acc.len() > 24) return {acc, "!"};
    end
    return acc;
  endfunction

  // Owners only in the outer region; the inner loop body owns nothing and
  // is left by an early return.
  function automatic int find_first(input string text, input byte c);
    string copy;
    copy = {text, "#"};
    for (int i = 0; i < copy.len(); i++) begin
      int code;
      code = copy[i];
      if (code == c) return i;
    end
    return -1;
  endfunction

  // Suspension inside nested regions that own a string and a wide value,
  // left by disabling the outer named block.
  task automatic waits(input int k, output string log);
    log = "";
    begin : outer
      string tag;
      tag = "o";
      for (int j = 0; j < 4; j++) begin : inner
        string t2;
        logic [127:0] w;
        t2 = {tag, $sformatf("%0d", j)};
        w = 128'(j + 1) << 100;
        #1;
        log = {log, t2, (w[127:100] == 28'(j + 1)) ? "+" : "-", " "};
        if (j == k) disable outer;
      end
      log = {log, "end"};
    end
  endtask

  function automatic int count(input string s, input int limit);
    return s.len() < limit ? s.len() : limit;
  endfunction

  function automatic string label(input int v);
    return $sformatf("L%0d", v);
  endfunction

  task automatic bump(ref int x, input string why);
    x += why.len();
  endtask

  // Class handles in a loop left by break, kept across delays.
  task automatic build(input int n, output int sum);
    Node keep;
    sum = 0;
    for (int i = 0; i < n; i++) begin
      Node tmp;
      tmp = new(i + 1);
      if (i == 0) keep = tmp;
      #1;
      sum += tmp.v + tmp.name.len();
      if (i == 3) break;
    end
    sum += keep.v * 100;
  endtask

  int q[$];
  string out;

  initial begin : main
    string s;
    int total;
    $display("%s|", join_upto(10, 7));
    $display("%s|", join_upto(40, 99));
    $display("find %0d %0d", find_first("abcdef", "d"), find_first("abc", "z"));
    waits(2, s);
    $display("%s at %0t", s, $time);
    waits(9, s);
    $display("%s at %0t", s, $time);
    total = 0;
    for (int r = 0; r < 6; r++) begin
      if (count({"abc", $sformatf("%0d", r * 100)}, 5) == 5 && r > 2) break;
      if (label(r) == "L1") continue;
      total += count(label(r * 11), 10);
    end
    $display("total %0d", total);
    q = '{1, 2, 3};
    for (int i = 0; i < 3; i++) begin
      bump(q[i], {"ab", $sformatf("%0d", i)});
      if (q[i] > 4) break;
    end
    $display("q %0d %0d %0d", q[0], q[1], q[2]);
    build(9, total);
    $display("build %0d at %0t", total, $time);
    fork
      begin : victim
        string mine;
        logic [80:0] wv;
        mine = "branch";
        wv = 81'(7) << 70;
        #3;
        out = $sformatf("%s %0h", mine, wv[80:70]);
        #10;
        out = "never";
      end
      #4;
    join_any
    disable fork;
    $display("%s at %0t", out, $time);
    begin
      string last;
      last = label(42);
      #1;
      $display("%s at %0t", last, $time);
      $finish;
    end
  end
endmodule
