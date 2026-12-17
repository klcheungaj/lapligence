`timescale 1ns / 1ps
// Narrow stores of every value-class width (1, 8, 16, 32 and 64-bit
// containers and the widths around them): nonblocking updates, blocking
// stores into block and task locals, combinational members and continuous
// assignments to nets, with X and Z entering and leaving, signed and
// two-state targets. See readme.md.
module tb;
  logic clk = 1'b0;
  logic [63:0] src = 64'h0;

  logic r1;
  logic [6:0] r7;
  logic [7:0] r8;
  logic [8:0] r9;
  logic [15:0] r16;
  logic [16:0] r17;
  logic [31:0] r32;
  logic [32:0] r33;
  logic [62:0] r63;
  logic [63:0] r64;
  logic signed [4:0] s5;
  logic signed [40:0] s41;
  bit [12:0] b13;
  bit signed [63:0] bs64;

  logic [8:0] c9;
  logic signed [16:0] cs17;
  logic [63:0] c64;
  wire [32:0] n33;
  wire signed [6:0] n7;

  always #5 clk = ~clk;

  always @(posedge clk) begin
    r1 <= src[0] ^ src[1];
    r7 <= src[6:0] + 7'd1;
    r8 <= src[7:0] - src[15:8];
    r9 <= src[8:0] | 9'h100;
    r16 <= src[15:0] * 16'd3;
    r17 <= {src[0], src[15:0]};
    r32 <= src[31:0] ^ src[63:32];
    r33 <= src[32:0] + 33'd1;
    r63 <= src[62:0] >> 1;
    r64 <= src + 64'd1;
    s5 <= $signed(src[4:0]) >>> 1;
    s41 <= $signed(src[40:0]) - 41'sd3;
    b13 <= src[12:0] + 13'd1;
    bs64 <= $signed(src) + 64'sd1;
  end

  always_comb c9 = src[8:0] ^ {1'b0, src[15:8]};
  always_comb cs17 = $signed(src[16:0]) + 17'sd1;
  always_comb c64 = src - 64'd2;
  assign n33 = src[32:0] & 33'h1_ffff_0000;
  assign n7 = $signed(src[6:0]) >>> 3;

  task automatic locals_task(input logic [15:0] v, output logic [16:0] sum, output bit [7:0] two);
    logic [16:0] t;
    logic signed [9:0] s;
    t = {1'b0, v} + 17'd1;
    s = $signed(v[9:0]) >>> 4;
    sum = t ^ {7'd0, $unsigned(s)};
    two = v[7:0] + 8'd1;
  endtask

  // Starts after time 0: whether the declaration initializer of clk is an
  // edge at time 0 is not what this source checks.
  initial begin : locals
    logic [8:0] t9;
    logic signed [16:0] t17;
    logic [63:0] t64;
    bit [31:0] t32;
    logic [16:0] sum;
    bit [7:0] two;
    #1;
    forever begin
      @(negedge clk);
      t9 = src[8:0] + 9'd5;
      t17 = $signed(src[16:0]) >>> 2;
      t64 = ~src;
      t32 = src[31:0] + 32'd7;
      locals_task(src[15:0], sum, two);
      $display("%0t locals t9=%b t17=%0d/%b t64=%h t32=%h sum=%b two=%b", $time, t9, t17, t17,
               t64, t32, sum, two);
    end
  end

  always @(posedge clk) begin
    #1;
    $display("%0t nba r1=%b r7=%b r8=%b r9=%b r16=%h r17=%b", $time, r1, r7, r8, r9, r16, r17);
    $display("%0t nba r32=%h r33=%h r63=%h r64=%h", $time, r32, r33, r63, r64);
    $display("%0t nba s5=%0d/%b s41=%0d/%h b13=%b bs64=%0d", $time, s5, s5, s41, s41, b13, bs64);
    $display("%0t comb c9=%b cs17=%0d/%b c64=%h n33=%h n7=%0d/%b", $time, c9, cs17, cs17, c64,
             n33, n7, n7);
  end

  initial begin
    #2 src = 64'h0123_4567_89ab_cdef;
    #10 src = 64'hffff_ffff_ffff_ffff;
    #10 src = 64'bx;
    #10 src = {32'hzzzz_zzzz, 32'h8000_0001};
    #10 src = 64'h8000_0000_0000_0000;
    #10 src = {60'h0, 4'bx01z};
    #10 src = 64'h7fff_ffff_ffff_fffe;
    #10 $finish;
  end
endmodule
