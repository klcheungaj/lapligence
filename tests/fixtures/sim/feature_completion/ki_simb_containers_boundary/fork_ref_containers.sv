// Container `ref` formals named in the branches of a fork-join: every branch
// reaches the caller's queue, dynamic and associative arrays, also from a
// nested fork, a call that passes the formal on and a wait on its size.
`timescale 1ns/1ns
module tb;
  int q[$];
  int d[];
  int a[string];
  logic [64:0] wq[$];
  task automatic add(ref int t[$], input int v);
    #1 t.push_back(v);
  endtask
  task automatic run(ref int rq[$], ref int rd[], ref int ra[string],
                     const ref logic [64:0] cw[$]);
    fork
      begin
        wait (rq.size() > 1);
        $display("%0t waited %p", $time, rq);
      end
      begin
        #1 rq.push_back(1);
        rd = new[3];
        rd[2] = 7;
        fork
          begin #1 rq.push_back(2); ra["x"] = rq.size(); end
          begin #2 add(rq, 3); end
        join
        $display("%0t inner %p %p %0d %0d", $time, rq, rd, ra["x"], cw.size());
      end
      begin
        #10 foreach (rq[i]) rd[0] += rq[i];
        $display("%0t cw %h", $time, cw[0]);
      end
    join
    $display("%0t done %p %p", $time, rq, rd);
  endtask
  initial begin
    wq.push_back({1'b1, 64'h0123456789abcdef});
    run(q, d, a, wq);
    $display("%0t q %p d %p a %0d %0d", $time, q, d, a.num(), a["x"]);
    $finish;
  end
endmodule
