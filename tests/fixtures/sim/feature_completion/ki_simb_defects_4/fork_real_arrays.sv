// Real-element fixed arrays that fork branches name (IEEE 1800-2009 9.3.2,
// 6.21): a join_none branch of a task outliving the call that declared the
// array, a join_any branch running past the parent's resumption, nested
// fork-join branches with foreach and $size, an input array formal read by
// a fork-join branch, and a branch-local array beside a parent array the
// parent writes after a join_none. See readme.md.
`timescale 1ns/1ps
module tb;
  task automatic spawn(int k);
    real ra[3] = '{1.5, 2.5, 3.5};
    shortreal sr[2][2];
    sr[1][1] = 0.1;
    fork
      begin
        #5 ra[0] += k;
        $display("detached k=%0d ra=%f %f %f sr=%f", k, ra[0], ra[1], ra[2], sr[1][1]);
      end
    join_none
    ra[2] = 9.25;
  endtask
  task automatic join_any_case();
    realtime rt[2] = '{1.0, 2.0};
    fork
      #1 rt[0] = 10.0;
      #3 $display("any late rt=%0t %0t", rt[0], rt[1]);
    join_any
    $display("any first rt=%0t", rt[0]);
    rt[1] = 20.0;
    #5;
  endtask
  task automatic nested();
    real na[2];
    fork
      begin
        na[0] = 1.0;
        fork
          begin #1 na[1] = na[0] + 1.0; end
          begin #2 foreach (na[i]) $display("nested na[%0d]=%f size=%0d", i, na[i], $size(na)); end
        join
      end
    join
    na = '{7.0, 8.0};
    $display("after %f %f", na[0], na[1]);
  endtask
  task automatic formal_join(input real fa[2]);
    fork
      #1 $display("formal %f %f", fa[0], fa[1]);
    join
  endtask
  initial begin
    automatic real pa[2][3];
    foreach (pa[i, j]) pa[i][j] = i * 10 + j;
    spawn(1);
    spawn(2);
    #10;
    join_any_case();
    nested();
    formal_join('{4.0, 5.0});
    fork
      begin
        automatic real local_b[2] = '{0.25, 0.75};
        #1 $display("branch local %f pa=%f", local_b[1], pa[1][2]);
      end
    join_none
    pa[1][2] = -1.0;
    #2 $display("done %0d %0d", $size(pa), $size(pa, 2));
    $finish;
  end
endmodule
