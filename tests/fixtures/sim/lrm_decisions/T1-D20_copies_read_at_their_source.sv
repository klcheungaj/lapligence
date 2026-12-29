// Decision T1-D20 (portable): a continuous assignment whose value is a read of
// another storage (a copy) updates its target whenever the source changes, so
// a reader that reads the target once the copy ran reads the source's value.
// llg lets the readers of such a copy inside one module instance read its
// source directly, and the copy has no process and no storage; here every
// reader runs half a clock after the sources changed, so the output is the
// same in any order the text allows. The copies are a net declaration
// assignment, a constant select, a sign extension into a variable, a
// two-state variable, a chain, and constant cells of a net array; the
// sources take x and z.
//
// IEEE 1800-2009 10.3.2 (SystemVerilog-1800-2009.txt L12819-12821):
//   "whenever an operand in the right-hand expression changes value, the whole
//   right-hand side shall be evaluated. If the new value is different from the
//   previous value, then the new value shall be assigned to the left-hand
//   side."
// IEEE 1800-2009 4.9.1 (L3507-3509): "A continuous assignment statement (see
//   10.3) corresponds to a process, sensitive to the source elements in the
//   expression. When the value of the expression changes, it causes an active
//   update event to be added to the event region, using current values to
//   determine the target."
// IEEE 1800-2009 4.7 (L3465-3466):
//   "One source of nondeterminism is the fact that active events can be taken
//   off the Active or Reactive event region and processed in any order."
`timescale 1ns/1ns
module stage #(parameter int N = 4) (input logic clk, input logic [7:0] din,
                                     output logic [15:0] sum);
  logic [7:0] r;
  wire [7:0] w1 = r;
  wire [3:0] w2;
  assign w2 = w1[7:4];
  logic signed [11:0] w3;
  assign w3 = 12'($signed(w2));
  bit [7:0] w4;
  assign w4 = r;
  wire [7:0] w5;
  assign w5 = w1;
  wire [7:0] cells[N];
  for (genvar i = 0; i < N; i++) begin : g
    localparam logic [7:0] START = 8'(i);
    localparam logic [7:0] STEP = 8'(i + 1);
    logic [7:0] p = START;
    always_ff @(posedge clk) p <= p + STEP;
    assign cells[i] = p;
  end
  wire [7:0] last;
  assign last = cells[N-1];
  logic [15:0] acc;
  always_comb acc = {4'h0, w3} + {8'h00, w4} + {8'h00, last} + {8'h00, cells[1]};
  always_ff @(posedge clk) begin
    r <= din;
    sum <= acc;
  end
  always @(negedge clk)
    if ($time > 0) $display("%0t w1=%b w2=%b w3=%h w4=%b w5=%b last=%h cell1=%h acc=%h", $time, w1, w2, w3,
             w4, w5, last, cells[1], acc);
endmodule

module tb;
  logic clk = 1'b0;
  logic [7:0] din = 8'h00;
  wire [15:0] sum;
  stage u(.clk(clk), .din(din), .sum(sum));
  always #5 clk = ~clk;
  initial begin
    @(negedge clk) din = 8'hc5;
    @(negedge clk) din = 8'b10x1_z0zx;
    @(negedge clk) din = 8'hzz;
    @(negedge clk) din = 8'h7e;
    @(negedge clk) din = 8'h01;
    @(negedge clk) $display("%0t sum=%h", $time, sum);
    @(negedge clk) $display("%0t sum=%h", $time, sum);
    $finish;
  end
endmodule
