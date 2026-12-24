// Container properties selected through computed handles in `wait`
// conditions: an element of a queue or associative array of handles, a
// handle property below one and a call. Each check evaluates the handle
// again, and the wait also wakes on what selects it (the array, its index,
// a handle property); a handle in a skipped operand is not evaluated.
`timescale 1ns/1ns
module tb;
  class S;
    int q[$];
  endclass
  class C;
    int q[$];
    int m[string];
    S sub;
    function new(); sub = new; endfunction
  endclass
  C list[$];
  C byname[string];
  C a, b;
  int i, calls;
  function automatic C get();
    calls++;
    return list[0];
  endfunction
  initial begin
    a = new;
    b = new;
    list.push_back(a);
    list.push_back(b);
    byname["a"] = a;
    fork
      begin
        wait (list[0].q.size() > 0);
        $display("%0t A %0d", $time, list[0].q[0]);
        wait (list[i].q.size() > 1);
        $display("%0t B %0d %0d", $time, i, list[i].q.size());
        wait (list[1].m.num() == 2 && list[1].sub.q.size() == 1);
        $display("%0t C %0d", $time, list[1].sub.q[0]);
        wait (list[0].q[0] == 9);
        $display("%0t D", $time);
        wait (list[1].sub.q.size() == 2);
        $display("%0t E %0d", $time, list[1].sub.q[1]);
        wait (byname["a"].q.size() == 2);
        $display("%0t F", $time);
        wait (get().q.size() == 3);
        $display("%0t G calls %0d", $time, calls);
      end
      begin
        #5 list[0].q.push_back(3);
        #5 b.q = '{1};
        #5 i = 1;
        #5 b.q.push_back(2);
        #5 b.m["x"] = 1;
        #5 b.sub.q.push_back(4);
        #5 b.m["y"] = 1;
        #5 begin
          C c;
          c = new;
          c.q.push_back(9);
          list.push_front(c);
        end
        #5 begin
          S s;
          s = new;
          s.q = '{5, 6};
          list[1].sub = s;
        end
        #5 begin
          C c;
          c = new;
          c.q = '{1, 2};
          byname["a"] = c;
        end
        #5 list[0].q.push_back(1);
        #5 list[0].q.push_back(2);
      end
    join
    $finish;
  end
endmodule
