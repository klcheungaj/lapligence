`timescale 1ns/1ns
// Nets driven in parts by instances of one child module whose part position
// is a parameter (an indexed part select, ascending and descending, or a bit
// select of the child's output port), by generate blocks whose part position
// is the block's constant, and by constant part selects: parts of
// 1 to 64 bits that start inside a word or cross into the next one, in nets
// of 8, 33, 65, 70, 99 and 300 bits, with x and z values entering and leaving.
// Readers: continuous assignments, child input ports (views of slices) and
// waiting processes.
module up_part #(parameter int W = 8, parameter int P = 0, parameter int K = 1)
    (input logic [K-1:0] d, output wire [W-1:0] o);
  assign o[P +: K] = d ^ {K{1'b1}};
endmodule

module down_part #(parameter int W = 8, parameter int P = 0, parameter int K = 1)
    (input logic [K-1:0] d, output wire [W-1:0] o);
  assign o[P -: K] = d;
endmodule

module one_bit #(parameter int W = 8, parameter int P = 0)
    (input logic d, output wire [W-1:0] o);
  assign o[P] = ~d;
endmodule

module view #(parameter int K = 1) (input wire [K-1:0] i, output wire [K-1:0] o);
  assign o = i;
endmodule

module tb;
  logic [4:0] s65 [0:12];
  logic [63:0] s300 [0:3];
  logic [43:0] s44;
  logic [7:0] s8;
  logic [32:0] s33;
  // 13 parts of 5 bits; the part at 60 crosses into the second word.
  wire [64:0] w65;
  for (genvar k = 0; k < 13; k++) begin : g65
    up_part #(.W(65), .P(5 * k), .K(5)) u (.d(s65[k]), .o(w65));
  end
  // Parts of 64 bits at 0, 64 and 128, 44 bits at 192, and 64 bits ending
  // at 299, which cross from the fourth word into the fifth.
  wire [299:0] w300;
  for (genvar k = 0; k < 3; k++) begin : g300
    up_part #(.W(300), .P(64 * k), .K(64)) u (.d(s300[k]), .o(w300));
  end
  up_part #(.W(300), .P(192), .K(44)) u44 (.d(s44), .o(w300));
  down_part #(.W(300), .P(299), .K(64)) d64 (.d(s300[3]), .o(w300));
  // One bit per instance.
  wire [7:0] w8;
  for (genvar k = 0; k < 8; k++) begin : g8
    one_bit #(.W(8), .P(k)) u (.d(s8[k]), .o(w8));
  end
  // Generate blocks of one shape; the parts at 63 cross into the second word.
  logic [8:0] s99 [0:10];
  wire [98:0] w99;
  for (genvar c = 0; c < 11; c++) begin : g99
    assign w99[c * 9 +: 9] = s99[c] ^ 9'(c);
  end
  logic [6:0] s70 [0:9];
  wire [69:0] w70;
  for (genvar c = 0; c < 10; c++) begin : g70
    assign w70[c * 7 + 6 -: 7] = s70[c];
  end
  // Constant parts.
  wire [32:0] w33;
  assign w33[32:20] = s33[32:20] + 13'd1;
  assign w33[19:0] = s33[19:0];
  // Readers: assignments of whole nets, views of slices, waiting processes.
  wire [7:0] sum8 = w8 + w65[7:0];
  wire [63:0] mid;
  view #(.K(64)) vm (.i(w300[100:37]), .o(mid));
  wire [4:0] edge65;
  view #(.K(5)) ve (.i(w65[64:60]), .o(edge65));
  integer w65_changes = 0, w300_changes = 0;
  always @(w65) w65_changes = w65_changes + 1;
  always @(w300) w300_changes = w300_changes + 1;

  task show;
    $display("%0t w65=%h w8=%b w33=%h sum8=%h edge65=%b", $time, w65, w8, w33, sum8, edge65);
    $display("%0t w300=%h mid=%h", $time, w300, mid);
    $display("%0t w99=%h w70=%h", $time, w99, w70);
  endtask

  initial begin
    #1 show;
    for (int k = 0; k < 13; k++) s65[k] = 5'(3 * k + 1);
    for (int k = 0; k < 4; k++) s300[k] = {32'(k + 1) * 32'h9e3779b9, 32'(k) ^ 32'h0f0f1234};
    s44 = 44'h123_4567_89ab;
    s8 = 8'h5a;
    s33 = 33'h1_2345_6789;
    for (int c = 0; c < 11; c++) s99[c] = 9'(37 * c + 5);
    for (int c = 0; c < 10; c++) s70[c] = 7'(11 * c + 3);
    #1 show;
    s65[12] = 5'b1x0z1;
    s300[3] = {32'hxxxx_0000, 32'h1234_zzzz};
    s300[1][63] = 1'bz;
    s8[3] = 1'bx;
    s33[20] = 1'bz;
    s99[7] = 9'b1_0xz0_1100;
    s70[9] = 7'bz;
    #1 show;
    s65[12] = 5'b10101;
    s300[3] = 64'h0123_4567_89ab_cdef;
    s300[1][63] = 1'b0;
    s8[3] = 1'b0;
    s33[20] = 1'b1;
    s99[7] = 9'h1a5;
    s70[9] = 7'h55;
    #1 show;
    s65[12] = 5'b10101;
    s300[3] = 64'h0123_4567_89ab_cdef;
    #1 show;
    for (int k = 0; k < 13; k++) s65[k] = ~s65[k];
    s300[0] = '1;
    s300[2] = 64'hx;
    s44 = 44'hz;
    s8 = 8'hff;
    s33 = '0;
    for (int c = 0; c < 11; c++) s99[c] = ~s99[c];
    s70[0] = 7'bx;
    #1 show;
    $display("changes w65=%0d w300=%0d", w65_changes, w300_changes);
    $finish;
  end
endmodule
