// Fixed arrays of real, shortreal and realtime elements declared in
// procedural blocks: automatic and static, one- and two-dimensional, with
// element and pattern writes, reads, foreach and $size (IEEE 1800-2009
// 7.4, 6.21, 20.7). A static array's initializer runs once,
// before any process; an automatic one's at each entry (6.21). See readme.md.
`timescale 1ns/1ps
module tb;
  logic clk = 1'b0;
  int hits;

  initial forever begin : acc
    static real total[2] = '{0.5, 0.25};
    automatic real step[2] = '{1.0, 2.0};
    @(posedge clk);
    total[0] += step[0];
    total[1] += step[1];
    step[0] = 100.0;
    hits++;
    $display("acc %0d: total=%f %f step0=%f", hits, total[0], total[1], step[0]);
  end

  initial begin
    automatic real ra[3];
    automatic real pa[3] = '{7.0, 8.0, 9.0};
    automatic shortreal sr[2][3];
    automatic realtime rt[0:1];
    real sum;
    ra[0] = 1.0;
    ra[2] = ra[0] + 0.5;
    foreach (sr[i, j]) sr[i][j] = shortreal'(real'(i) + real'(j) * 0.5);
    rt = '{1.5, 2.5};
    pa = '{pa[2], pa[1], pa[0]};
    foreach (pa[k]) sum += pa[k];
    $display("ra=%f %f %f", ra[0], ra[1], ra[2]);
    $display("pa=%f %f %f sum=%f", pa[0], pa[1], pa[2], sum);
    $display("sr=%f %f size=%0d,%0d", sr[1][2], sr[0][1], $size(sr), $size(sr, 2));
    $display("rt=%f %f size=%0d", rt[0], rt[1], $size(rt));
    $display("rtoi=%0d", $rtoi(pa[0]));
    fork
      begin
        automatic real fb[2] = '{0.125, 0.375};
        #1 fb[1] = fb[1] * 2;
        $display("branch fb=%f %f", fb[0], fb[1]);
      end
    join
    repeat (3) begin
      #1 clk = 1'b1;
      #1 clk = 1'b0;
    end
    $finish;
  end
endmodule
