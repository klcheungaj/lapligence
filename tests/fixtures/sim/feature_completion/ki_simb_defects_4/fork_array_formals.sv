// Array formals of a task that its fork-join_none branches name (IEEE
// 1800-2009 9.3.2, 13.3, 6.21): input, output and inout real and
// descriptor-backed arrays. Each activation's formal outlives the call in
// the branch; an output or inout is copied to the actual when the task
// returns, before the branch runs. See readme.md.
`timescale 1ns/1ps
module tb;
  task automatic t_in(input real fa[2], input logic [31:0] wa[40000]);
    fork
      begin
        #1 $display("in: fa=%f %f wa=%0d", fa[0], fa[1], wa[39999]);
        fa[0] = 9.0;
      end
      #2 $display("in later: fa=%f", fa[0]);
    join_none
    fa[1] = 5.0;
  endtask
  task automatic t_out(output real oa[2], inout logic [31:0] ia[40000]);
    oa = '{1.0, 2.0};
    ia[1] = ia[1] + 1;
    fork
      #1 $display("out: oa=%f ia=%0d", oa[1], ia[1]);
    join_none
    oa[1] = 3.0;
  endtask
  real o[2];
  logic [31:0] w[40000];
  initial begin
    w[39999] = 3;
    w[1] = 4;
    t_in('{1.0, 2.0}, w);
    t_out(o, w);
    $display("after: o=%f %f w=%0d", o[0], o[1], w[1]);
    #3 $finish;
  end
endmodule
