// Fixed arrays too wide for one packed value (descriptor storage) and real
// arrays named by fork branches (IEEE 1800-2009 9.3.2, 6.21): a join_none
// branch of a process and of a task reads and writes the declaring
// activation's array after the parent changed it, and a fork-join branch
// of a task borrows it. See readme.md.
`timescale 1ns/1ps
module tb;
  task automatic t(input int k);
    logic [31:0] wide[40000];
    wide[39999] = k;
    fork
      #1 $display("join wide=%0d", wide[39999]);
    join
    fork
      begin #3 $display("join_none wide=%0d", wide[39999]); end
    join_none
    wide[39999] = k + 1;
  endtask
  initial begin
    automatic logic [31:0] big[40000];
    automatic real rr[2];
    big[7] = 77;
    rr[1] = 0.5;
    fork
      begin
        #2 $display("big=%0d rr=%f", big[7], rr[1]);
        big[7] = 78;
      end
    join_none
    big[7] = 76;
    #1 rr[1] = 1.5;
    t(5);
    #4 $display("parent big=%0d", big[7]);
    $finish;
  end
endmodule
