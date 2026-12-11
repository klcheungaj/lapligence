// A chain of instances connected through an array of nets: each cell has one
// driver (the first by a continuous assignment, the others by an output port)
// and one reader port, so it holds its driver's value. A run-time index and
// hierarchical names read the same cells.
`timescale 1ns / 1ns
module stage(input wire [15:0] a, output logic [15:0] b);
  always_comb begin
    if (a[0]) b = a + 16'd7;
    else b = {a[7:0], a[15:8]} ^ 16'h1234;
  end
endmodule

module tb;
  localparam int N = 8;
  logic clk = 1'b0;
  logic [31:0] cnt = 32'd0;
  logic [31:0] acc = 32'd0;
  logic [15:0] picked;
  wire [15:0] x[N+1];
  assign x[0] = cnt[15:0];
  for (genvar i = 0; i < N; i++) begin : g
    stage u(.a(x[i]), .b(x[i+1]));
  end
  always_comb picked = x[cnt % (N + 1)];
  always #1 clk = ~clk;
  always_ff @(posedge clk) begin
    cnt <= cnt + 32'd1;
    acc <= acc + {16'd0, x[N]} + {16'd0, picked};
  end
  always @(negedge clk)
    if ($time > 0 && (cnt < 4 || cnt % 8 == 0))
      $display("t=%0t cnt=%0d x0=%h x4=%h x8=%h picked=%h acc=%h", $time, cnt, x[0], x[4], x[N],
               picked, acc);
  always @(x[3]) if ($time < 4) $display("t=%0t x3=%h", $time, x[3]);
  initial begin
    repeat (24) @(posedge clk);
    $display("acc=%h x1=%h b3=%h a5=%h", acc, x[1], g[3].u.b, g[5].u.a);
    $finish;
  end
endmodule
