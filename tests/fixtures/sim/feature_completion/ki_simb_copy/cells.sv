`timescale 1ns/1ns
// Constant cells of a net array, each driven by one copy of a lane's
// register: readers read them at constant indices, one through a chain. A
// second array is also read at an index known only at run time, so its
// copies keep their cells.
module cells #(parameter int N = 4) (input logic clk, input logic [1:0] sel,
                                     output logic [7:0] pick, output logic [7:0] sum);
  wire [7:0] pw[N];
  wire [7:0] dw[N];
  for (genvar j = 0; j < N; j++) begin : g
    localparam logic [7:0] START = 8'(j * 3);
    localparam logic [7:0] STEP = 8'(j + 1);
    logic [7:0] r = START;
    logic [7:0] d = ~START;
    always_ff @(posedge clk) begin
      r <= r + STEP;
      d <= d - STEP;
    end
    assign pw[j] = r;
    assign dw[j] = d;
  end
  wire [7:0] last;
  assign last = pw[N-1];
  wire [7:0] again;
  assign again = last;
  always_comb pick = dw[sel];
  always_ff @(posedge clk) sum <= pw[0] + pw[1] + again + dw[2];
  always @(negedge clk)
    if ($time > 0)
      $display("%0t pw=%h,%h,%h,%h again=%h pick=%h sum=%h", $time, pw[0], pw[1], pw[2], pw[3],
               again, pick, sum);
endmodule

module tb;
  logic clk = 1'b0;
  logic [1:0] sel = 2'd0;
  wire [7:0] pick, sum;
  cells u(.clk(clk), .sel(sel), .pick(pick), .sum(sum));
  always #5 clk = ~clk;
  initial begin
    repeat (6) @(posedge clk) #1 sel = sel + 2'd1;
    @(negedge clk) $display("%0t pick=%h sum=%h", $time, pick, sum);
    $finish;
  end
endmodule
