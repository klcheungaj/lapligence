// Assertions and sampled value functions over array elements that keep
// shadows: `$rose` of an element bit, `$past` of an element, `$stable` of
// an element selected by a run-time index, and a procedural `$sampled`.
// Assertions read the values sampled before the edge's commit; the array's
// Preponed image follows the cells the shadows write.
`timescale 1ns / 1ns
module tb;
  logic clk = 0;
  int i = 0;
  logic [3:0] m[0:2] = '{default: 4'd0};

  always @(posedge clk) begin
    m[0] <= m[0] + 4'd1;
    m[1] <= m[0];
    m[i] <= m[i] + 4'd2;
    $display("%0t sampled: m0=%0d m1=%0d now: m0=%0d", $time, $sampled(m[0]), $sampled(m[1]),
             m[0]);
  end

  rose_bit: cover property (@(posedge clk) $rose(m[0][1]))
    $display("%0t rose m0[1]", $time);
  past_m0: assert property (@(posedge clk) $past(m[0]) == m[1])
    else $display("%0t past m0 differs from m1=%0d", $time, m[1]);
  stable_mi: cover property (@(posedge clk) $stable(m[i]))
    $display("%0t stable m[%0d]=%0d", $time, i, m[i]);

  initial begin
    repeat (6) begin
      #5 clk = 1;
      #5 clk = 0;
      i = (i + 1) % 3;
    end
    $finish;
  end
endmodule
