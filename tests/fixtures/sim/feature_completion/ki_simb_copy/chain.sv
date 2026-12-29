`timescale 1ns/1ns
// Copies inside generate iterations: each lane decodes its register through a
// chain of copies (a whole copy, a net declaration assignment, a constant
// select, a sign extension into a signed variable and a two-state copy) into
// its term; a reduction reads the terms at an index known only at run time.
module lanes #(parameter int N = 4) (input logic clk, input logic [4*N-1:0] code,
                                     output logic [15:0] total);
  logic [3:0] r[N];
  wire [7:0] terms[N];
  for (genvar c = 0; c < N; c++) begin : gen_lane
    always_ff @(posedge clk) r[c] <= code[4*c+:4];
    wire [3:0] x0;
    assign x0 = r[c];
    wire [3:0] x1 = x0;
    wire [1:0] hi;
    assign hi = x1[3:2];
    logic signed [7:0] wide;
    assign wide = 8'($signed(hi));
    bit [3:0] two;
    assign two = x1;
    assign terms[c] = {wide[7:4], two} ^ {4'h0, x0};
  end
  logic [15:0] sum;
  always_comb begin
    sum = '0;
    for (int c = 0; c < N; c++) sum = sum + {8'h00, terms[c]};
  end
  always_ff @(posedge clk) total <= sum;
  always @(negedge clk)
    if ($time > 0)
      $display("%0t terms=%b,%b,%b,%b sum=%h", $time, terms[3], terms[2], terms[1], terms[0], sum);
endmodule

module tb;
  logic clk = 1'b0;
  logic [15:0] code = 16'h0000;
  wire [15:0] total;
  lanes u(.clk(clk), .code(code), .total(total));
  always #5 clk = ~clk;
  initial begin
    @(negedge clk) code = 16'hc5a3;
    @(negedge clk) code = 16'b1x0z_0110_zzzz_1001;
    @(negedge clk) code = 16'h8421;
    @(negedge clk) code = 16'hffff;
    @(negedge clk) $display("%0t total=%h", $time, total);
    @(negedge clk) $display("%0t total=%h", $time, total);
    $finish;
  end
endmodule
