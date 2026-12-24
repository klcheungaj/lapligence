// Container properties selected through computed handles in event controls:
// the control evaluates each source, with its handle, when it arms and after
// each wake, and wakes on what selects the handle too.
`timescale 1ns/1ns
module tb;
  class S;
    int q[$];
  endclass
  class C;
    int q[$];
    S sub;
    function new(); sub = new; endfunction
  endclass
  C list[$];
  C a, b;
  int i;
  initial begin
    a = new;
    b = new;
    list.push_back(a);
    list.push_back(b);
    b.q = '{1, 2};
    fork
      begin
        @(list[0].q.size()) $display("%0t A %0d", $time, list[0].q.size());
        @(list[i].q.size()) $display("%0t B %0d", $time, i);
        @(list[1].sub.q.size() or list[0].q[0]) $display("%0t C", $time);
        @(list[1].sub.q.size()) $display("%0t D %0d", $time, list[1].sub.q.size());
      end
      begin
        #5 list[0].q.push_back(3);
        #5 i = 1;
        #5 a.q[0] = 4;
        #5 begin
          S s;
          s = new;
          s.q = '{5, 6, 7};
          list[1].sub = s;
        end
      end
    join
    $finish;
  end
endmodule
