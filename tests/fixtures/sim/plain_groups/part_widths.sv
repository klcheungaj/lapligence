`timescale 1ns/1ns
// Nets of 1 to 300 bits driven in parts of 1 to 129 bits (readme.md):
// indexed parts at instance positions that tile the net, the last one leaving
// it; constant parts whose bounds are instance parameters; indexed parts of
// generate blocks from the top down; one instance per bit. The sources take
// known values, then x and z, known values again and all ones; every net is
// printed after each change.
module up_p #(parameter int W = 8, parameter int P = 0, parameter int K = 1)
  (input logic [K-1:0] d, output wire [W-1:0] o);
  assign o[P +: K] = d;
endmodule
module pt_p #(parameter int W = 8, parameter int P = 0, parameter int K = 1)
  (input logic [K-1:0] d, output wire [W-1:0] o);
  assign o[P + K - 1 : P] = ~d;
endmodule
module bit_p #(parameter int W = 8, parameter int P = 0)
  (input logic d, output wire [W-1:0] o);
  assign o[P] = d;
endmodule
module tb;
  logic [0:0] s_1_1 [0:0];
  wire [0:0] u_1_1, p_1_1, g_1_1;
  for (genvar i = 0; i < 1; i++) begin : gu_1_1
    up_p #(.W(1), .P(1 * i), .K(1)) u (.d(s_1_1[i]), .o(u_1_1));
    localparam int L = 1 - 1 * i < 1 ? 1 - 1 * i : 1;
    pt_p #(.W(1), .P(1 * i), .K(L)) p (.d(s_1_1[i][L-1:0]), .o(p_1_1));
    assign g_1_1[0 - 1 * i -: 1] = s_1_1[i] ^ 1'(i);
  end
  logic [0:0] s_32_1 [0:31];
  wire [31:0] u_32_1, p_32_1, g_32_1;
  for (genvar i = 0; i < 32; i++) begin : gu_32_1
    up_p #(.W(32), .P(1 * i), .K(1)) u (.d(s_32_1[i]), .o(u_32_1));
    localparam int L = 32 - 1 * i < 1 ? 32 - 1 * i : 1;
    pt_p #(.W(32), .P(1 * i), .K(L)) p (.d(s_32_1[i][L-1:0]), .o(p_32_1));
    assign g_32_1[31 - 1 * i -: 1] = s_32_1[i] ^ 1'(i);
  end
  logic [4:0] s_32_5 [0:6];
  wire [31:0] u_32_5, p_32_5, g_32_5;
  for (genvar i = 0; i < 7; i++) begin : gu_32_5
    up_p #(.W(32), .P(5 * i), .K(5)) u (.d(s_32_5[i]), .o(u_32_5));
    localparam int L = 32 - 5 * i < 5 ? 32 - 5 * i : 5;
    pt_p #(.W(32), .P(5 * i), .K(L)) p (.d(s_32_5[i][L-1:0]), .o(p_32_5));
    assign g_32_5[31 - 5 * i -: 5] = s_32_5[i] ^ 5'(i);
  end
  logic [0:0] s_33_1 [0:32];
  wire [32:0] u_33_1, p_33_1, g_33_1;
  for (genvar i = 0; i < 33; i++) begin : gu_33_1
    up_p #(.W(33), .P(1 * i), .K(1)) u (.d(s_33_1[i]), .o(u_33_1));
    localparam int L = 33 - 1 * i < 1 ? 33 - 1 * i : 1;
    pt_p #(.W(33), .P(1 * i), .K(L)) p (.d(s_33_1[i][L-1:0]), .o(p_33_1));
    assign g_33_1[32 - 1 * i -: 1] = s_33_1[i] ^ 1'(i);
  end
  logic [4:0] s_33_5 [0:6];
  wire [32:0] u_33_5, p_33_5, g_33_5;
  for (genvar i = 0; i < 7; i++) begin : gu_33_5
    up_p #(.W(33), .P(5 * i), .K(5)) u (.d(s_33_5[i]), .o(u_33_5));
    localparam int L = 33 - 5 * i < 5 ? 33 - 5 * i : 5;
    pt_p #(.W(33), .P(5 * i), .K(L)) p (.d(s_33_5[i][L-1:0]), .o(p_33_5));
    assign g_33_5[32 - 5 * i -: 5] = s_33_5[i] ^ 5'(i);
  end
  logic [32:0] s_33_33 [0:0];
  wire [32:0] u_33_33, p_33_33, g_33_33;
  for (genvar i = 0; i < 1; i++) begin : gu_33_33
    up_p #(.W(33), .P(33 * i), .K(33)) u (.d(s_33_33[i]), .o(u_33_33));
    localparam int L = 33 - 33 * i < 33 ? 33 - 33 * i : 33;
    pt_p #(.W(33), .P(33 * i), .K(L)) p (.d(s_33_33[i][L-1:0]), .o(p_33_33));
    assign g_33_33[32 - 33 * i -: 33] = s_33_33[i] ^ 33'(i);
  end
  logic [0:0] s_64_1 [0:63];
  wire [63:0] u_64_1, p_64_1, g_64_1;
  for (genvar i = 0; i < 64; i++) begin : gu_64_1
    up_p #(.W(64), .P(1 * i), .K(1)) u (.d(s_64_1[i]), .o(u_64_1));
    localparam int L = 64 - 1 * i < 1 ? 64 - 1 * i : 1;
    pt_p #(.W(64), .P(1 * i), .K(L)) p (.d(s_64_1[i][L-1:0]), .o(p_64_1));
    assign g_64_1[63 - 1 * i -: 1] = s_64_1[i] ^ 1'(i);
  end
  logic [4:0] s_64_5 [0:12];
  wire [63:0] u_64_5, p_64_5, g_64_5;
  for (genvar i = 0; i < 13; i++) begin : gu_64_5
    up_p #(.W(64), .P(5 * i), .K(5)) u (.d(s_64_5[i]), .o(u_64_5));
    localparam int L = 64 - 5 * i < 5 ? 64 - 5 * i : 5;
    pt_p #(.W(64), .P(5 * i), .K(L)) p (.d(s_64_5[i][L-1:0]), .o(p_64_5));
    assign g_64_5[63 - 5 * i -: 5] = s_64_5[i] ^ 5'(i);
  end
  logic [32:0] s_64_33 [0:1];
  wire [63:0] u_64_33, p_64_33, g_64_33;
  for (genvar i = 0; i < 2; i++) begin : gu_64_33
    up_p #(.W(64), .P(33 * i), .K(33)) u (.d(s_64_33[i]), .o(u_64_33));
    localparam int L = 64 - 33 * i < 33 ? 64 - 33 * i : 33;
    pt_p #(.W(64), .P(33 * i), .K(L)) p (.d(s_64_33[i][L-1:0]), .o(p_64_33));
    assign g_64_33[63 - 33 * i -: 33] = s_64_33[i] ^ 33'(i);
  end
  logic [63:0] s_64_64 [0:0];
  wire [63:0] u_64_64, p_64_64, g_64_64;
  for (genvar i = 0; i < 1; i++) begin : gu_64_64
    up_p #(.W(64), .P(64 * i), .K(64)) u (.d(s_64_64[i]), .o(u_64_64));
    localparam int L = 64 - 64 * i < 64 ? 64 - 64 * i : 64;
    pt_p #(.W(64), .P(64 * i), .K(L)) p (.d(s_64_64[i][L-1:0]), .o(p_64_64));
    assign g_64_64[63 - 64 * i -: 64] = s_64_64[i] ^ 64'(i);
  end
  logic [0:0] s_65_1 [0:64];
  wire [64:0] u_65_1, p_65_1, g_65_1;
  for (genvar i = 0; i < 65; i++) begin : gu_65_1
    up_p #(.W(65), .P(1 * i), .K(1)) u (.d(s_65_1[i]), .o(u_65_1));
    localparam int L = 65 - 1 * i < 1 ? 65 - 1 * i : 1;
    pt_p #(.W(65), .P(1 * i), .K(L)) p (.d(s_65_1[i][L-1:0]), .o(p_65_1));
    assign g_65_1[64 - 1 * i -: 1] = s_65_1[i] ^ 1'(i);
  end
  logic [4:0] s_65_5 [0:12];
  wire [64:0] u_65_5, p_65_5, g_65_5;
  for (genvar i = 0; i < 13; i++) begin : gu_65_5
    up_p #(.W(65), .P(5 * i), .K(5)) u (.d(s_65_5[i]), .o(u_65_5));
    localparam int L = 65 - 5 * i < 5 ? 65 - 5 * i : 5;
    pt_p #(.W(65), .P(5 * i), .K(L)) p (.d(s_65_5[i][L-1:0]), .o(p_65_5));
    assign g_65_5[64 - 5 * i -: 5] = s_65_5[i] ^ 5'(i);
  end
  logic [32:0] s_65_33 [0:1];
  wire [64:0] u_65_33, p_65_33, g_65_33;
  for (genvar i = 0; i < 2; i++) begin : gu_65_33
    up_p #(.W(65), .P(33 * i), .K(33)) u (.d(s_65_33[i]), .o(u_65_33));
    localparam int L = 65 - 33 * i < 33 ? 65 - 33 * i : 33;
    pt_p #(.W(65), .P(33 * i), .K(L)) p (.d(s_65_33[i][L-1:0]), .o(p_65_33));
    assign g_65_33[64 - 33 * i -: 33] = s_65_33[i] ^ 33'(i);
  end
  logic [63:0] s_65_64 [0:1];
  wire [64:0] u_65_64, p_65_64, g_65_64;
  for (genvar i = 0; i < 2; i++) begin : gu_65_64
    up_p #(.W(65), .P(64 * i), .K(64)) u (.d(s_65_64[i]), .o(u_65_64));
    localparam int L = 65 - 64 * i < 64 ? 65 - 64 * i : 64;
    pt_p #(.W(65), .P(64 * i), .K(L)) p (.d(s_65_64[i][L-1:0]), .o(p_65_64));
    assign g_65_64[64 - 64 * i -: 64] = s_65_64[i] ^ 64'(i);
  end
  logic [64:0] s_65_65 [0:0];
  wire [64:0] u_65_65, p_65_65, g_65_65;
  for (genvar i = 0; i < 1; i++) begin : gu_65_65
    up_p #(.W(65), .P(65 * i), .K(65)) u (.d(s_65_65[i]), .o(u_65_65));
    localparam int L = 65 - 65 * i < 65 ? 65 - 65 * i : 65;
    pt_p #(.W(65), .P(65 * i), .K(L)) p (.d(s_65_65[i][L-1:0]), .o(p_65_65));
    assign g_65_65[64 - 65 * i -: 65] = s_65_65[i] ^ 65'(i);
  end
  logic [0:0] s_128_1 [0:127];
  wire [127:0] u_128_1, p_128_1, g_128_1;
  for (genvar i = 0; i < 128; i++) begin : gu_128_1
    up_p #(.W(128), .P(1 * i), .K(1)) u (.d(s_128_1[i]), .o(u_128_1));
    localparam int L = 128 - 1 * i < 1 ? 128 - 1 * i : 1;
    pt_p #(.W(128), .P(1 * i), .K(L)) p (.d(s_128_1[i][L-1:0]), .o(p_128_1));
    assign g_128_1[127 - 1 * i -: 1] = s_128_1[i] ^ 1'(i);
  end
  logic [4:0] s_128_5 [0:25];
  wire [127:0] u_128_5, p_128_5, g_128_5;
  for (genvar i = 0; i < 26; i++) begin : gu_128_5
    up_p #(.W(128), .P(5 * i), .K(5)) u (.d(s_128_5[i]), .o(u_128_5));
    localparam int L = 128 - 5 * i < 5 ? 128 - 5 * i : 5;
    pt_p #(.W(128), .P(5 * i), .K(L)) p (.d(s_128_5[i][L-1:0]), .o(p_128_5));
    assign g_128_5[127 - 5 * i -: 5] = s_128_5[i] ^ 5'(i);
  end
  logic [32:0] s_128_33 [0:3];
  wire [127:0] u_128_33, p_128_33, g_128_33;
  for (genvar i = 0; i < 4; i++) begin : gu_128_33
    up_p #(.W(128), .P(33 * i), .K(33)) u (.d(s_128_33[i]), .o(u_128_33));
    localparam int L = 128 - 33 * i < 33 ? 128 - 33 * i : 33;
    pt_p #(.W(128), .P(33 * i), .K(L)) p (.d(s_128_33[i][L-1:0]), .o(p_128_33));
    assign g_128_33[127 - 33 * i -: 33] = s_128_33[i] ^ 33'(i);
  end
  logic [63:0] s_128_64 [0:1];
  wire [127:0] u_128_64, p_128_64, g_128_64;
  for (genvar i = 0; i < 2; i++) begin : gu_128_64
    up_p #(.W(128), .P(64 * i), .K(64)) u (.d(s_128_64[i]), .o(u_128_64));
    localparam int L = 128 - 64 * i < 64 ? 128 - 64 * i : 64;
    pt_p #(.W(128), .P(64 * i), .K(L)) p (.d(s_128_64[i][L-1:0]), .o(p_128_64));
    assign g_128_64[127 - 64 * i -: 64] = s_128_64[i] ^ 64'(i);
  end
  logic [64:0] s_128_65 [0:1];
  wire [127:0] u_128_65, p_128_65, g_128_65;
  for (genvar i = 0; i < 2; i++) begin : gu_128_65
    up_p #(.W(128), .P(65 * i), .K(65)) u (.d(s_128_65[i]), .o(u_128_65));
    localparam int L = 128 - 65 * i < 65 ? 128 - 65 * i : 65;
    pt_p #(.W(128), .P(65 * i), .K(L)) p (.d(s_128_65[i][L-1:0]), .o(p_128_65));
    assign g_128_65[127 - 65 * i -: 65] = s_128_65[i] ^ 65'(i);
  end
  logic [0:0] s_129_1 [0:128];
  wire [128:0] u_129_1, p_129_1, g_129_1;
  for (genvar i = 0; i < 129; i++) begin : gu_129_1
    up_p #(.W(129), .P(1 * i), .K(1)) u (.d(s_129_1[i]), .o(u_129_1));
    localparam int L = 129 - 1 * i < 1 ? 129 - 1 * i : 1;
    pt_p #(.W(129), .P(1 * i), .K(L)) p (.d(s_129_1[i][L-1:0]), .o(p_129_1));
    assign g_129_1[128 - 1 * i -: 1] = s_129_1[i] ^ 1'(i);
  end
  logic [4:0] s_129_5 [0:25];
  wire [128:0] u_129_5, p_129_5, g_129_5;
  for (genvar i = 0; i < 26; i++) begin : gu_129_5
    up_p #(.W(129), .P(5 * i), .K(5)) u (.d(s_129_5[i]), .o(u_129_5));
    localparam int L = 129 - 5 * i < 5 ? 129 - 5 * i : 5;
    pt_p #(.W(129), .P(5 * i), .K(L)) p (.d(s_129_5[i][L-1:0]), .o(p_129_5));
    assign g_129_5[128 - 5 * i -: 5] = s_129_5[i] ^ 5'(i);
  end
  logic [32:0] s_129_33 [0:3];
  wire [128:0] u_129_33, p_129_33, g_129_33;
  for (genvar i = 0; i < 4; i++) begin : gu_129_33
    up_p #(.W(129), .P(33 * i), .K(33)) u (.d(s_129_33[i]), .o(u_129_33));
    localparam int L = 129 - 33 * i < 33 ? 129 - 33 * i : 33;
    pt_p #(.W(129), .P(33 * i), .K(L)) p (.d(s_129_33[i][L-1:0]), .o(p_129_33));
    assign g_129_33[128 - 33 * i -: 33] = s_129_33[i] ^ 33'(i);
  end
  logic [63:0] s_129_64 [0:2];
  wire [128:0] u_129_64, p_129_64, g_129_64;
  for (genvar i = 0; i < 3; i++) begin : gu_129_64
    up_p #(.W(129), .P(64 * i), .K(64)) u (.d(s_129_64[i]), .o(u_129_64));
    localparam int L = 129 - 64 * i < 64 ? 129 - 64 * i : 64;
    pt_p #(.W(129), .P(64 * i), .K(L)) p (.d(s_129_64[i][L-1:0]), .o(p_129_64));
    assign g_129_64[128 - 64 * i -: 64] = s_129_64[i] ^ 64'(i);
  end
  logic [64:0] s_129_65 [0:1];
  wire [128:0] u_129_65, p_129_65, g_129_65;
  for (genvar i = 0; i < 2; i++) begin : gu_129_65
    up_p #(.W(129), .P(65 * i), .K(65)) u (.d(s_129_65[i]), .o(u_129_65));
    localparam int L = 129 - 65 * i < 65 ? 129 - 65 * i : 65;
    pt_p #(.W(129), .P(65 * i), .K(L)) p (.d(s_129_65[i][L-1:0]), .o(p_129_65));
    assign g_129_65[128 - 65 * i -: 65] = s_129_65[i] ^ 65'(i);
  end
  logic [128:0] s_129_129 [0:0];
  wire [128:0] u_129_129, p_129_129, g_129_129;
  for (genvar i = 0; i < 1; i++) begin : gu_129_129
    up_p #(.W(129), .P(129 * i), .K(129)) u (.d(s_129_129[i]), .o(u_129_129));
    localparam int L = 129 - 129 * i < 129 ? 129 - 129 * i : 129;
    pt_p #(.W(129), .P(129 * i), .K(L)) p (.d(s_129_129[i][L-1:0]), .o(p_129_129));
    assign g_129_129[128 - 129 * i -: 129] = s_129_129[i] ^ 129'(i);
  end
  logic [0:0] s_300_1 [0:299];
  wire [299:0] u_300_1, p_300_1, g_300_1;
  for (genvar i = 0; i < 300; i++) begin : gu_300_1
    up_p #(.W(300), .P(1 * i), .K(1)) u (.d(s_300_1[i]), .o(u_300_1));
    localparam int L = 300 - 1 * i < 1 ? 300 - 1 * i : 1;
    pt_p #(.W(300), .P(1 * i), .K(L)) p (.d(s_300_1[i][L-1:0]), .o(p_300_1));
    assign g_300_1[299 - 1 * i -: 1] = s_300_1[i] ^ 1'(i);
  end
  logic [4:0] s_300_5 [0:59];
  wire [299:0] u_300_5, p_300_5, g_300_5;
  for (genvar i = 0; i < 60; i++) begin : gu_300_5
    up_p #(.W(300), .P(5 * i), .K(5)) u (.d(s_300_5[i]), .o(u_300_5));
    localparam int L = 300 - 5 * i < 5 ? 300 - 5 * i : 5;
    pt_p #(.W(300), .P(5 * i), .K(L)) p (.d(s_300_5[i][L-1:0]), .o(p_300_5));
    assign g_300_5[299 - 5 * i -: 5] = s_300_5[i] ^ 5'(i);
  end
  logic [32:0] s_300_33 [0:9];
  wire [299:0] u_300_33, p_300_33, g_300_33;
  for (genvar i = 0; i < 10; i++) begin : gu_300_33
    up_p #(.W(300), .P(33 * i), .K(33)) u (.d(s_300_33[i]), .o(u_300_33));
    localparam int L = 300 - 33 * i < 33 ? 300 - 33 * i : 33;
    pt_p #(.W(300), .P(33 * i), .K(L)) p (.d(s_300_33[i][L-1:0]), .o(p_300_33));
    assign g_300_33[299 - 33 * i -: 33] = s_300_33[i] ^ 33'(i);
  end
  logic [63:0] s_300_64 [0:4];
  wire [299:0] u_300_64, p_300_64, g_300_64;
  for (genvar i = 0; i < 5; i++) begin : gu_300_64
    up_p #(.W(300), .P(64 * i), .K(64)) u (.d(s_300_64[i]), .o(u_300_64));
    localparam int L = 300 - 64 * i < 64 ? 300 - 64 * i : 64;
    pt_p #(.W(300), .P(64 * i), .K(L)) p (.d(s_300_64[i][L-1:0]), .o(p_300_64));
    assign g_300_64[299 - 64 * i -: 64] = s_300_64[i] ^ 64'(i);
  end
  logic [64:0] s_300_65 [0:4];
  wire [299:0] u_300_65, p_300_65, g_300_65;
  for (genvar i = 0; i < 5; i++) begin : gu_300_65
    up_p #(.W(300), .P(65 * i), .K(65)) u (.d(s_300_65[i]), .o(u_300_65));
    localparam int L = 300 - 65 * i < 65 ? 300 - 65 * i : 65;
    pt_p #(.W(300), .P(65 * i), .K(L)) p (.d(s_300_65[i][L-1:0]), .o(p_300_65));
    assign g_300_65[299 - 65 * i -: 65] = s_300_65[i] ^ 65'(i);
  end
  logic [128:0] s_300_129 [0:2];
  wire [299:0] u_300_129, p_300_129, g_300_129;
  for (genvar i = 0; i < 3; i++) begin : gu_300_129
    up_p #(.W(300), .P(129 * i), .K(129)) u (.d(s_300_129[i]), .o(u_300_129));
    localparam int L = 300 - 129 * i < 129 ? 300 - 129 * i : 129;
    pt_p #(.W(300), .P(129 * i), .K(L)) p (.d(s_300_129[i][L-1:0]), .o(p_300_129));
    assign g_300_129[299 - 129 * i -: 129] = s_300_129[i] ^ 129'(i);
  end
  logic [0:0] s_1_b;
  wire [0:0] b_1_b;
  for (genvar i = 0; i < 1; i++) begin : gb_1_b
    bit_p #(.W(1), .P(i)) b (.d(s_1_b[i]), .o(b_1_b));
  end
  logic [31:0] s_32_b;
  wire [31:0] b_32_b;
  for (genvar i = 0; i < 32; i++) begin : gb_32_b
    bit_p #(.W(32), .P(i)) b (.d(s_32_b[i]), .o(b_32_b));
  end
  logic [32:0] s_33_b;
  wire [32:0] b_33_b;
  for (genvar i = 0; i < 33; i++) begin : gb_33_b
    bit_p #(.W(33), .P(i)) b (.d(s_33_b[i]), .o(b_33_b));
  end
  logic [63:0] s_64_b;
  wire [63:0] b_64_b;
  for (genvar i = 0; i < 64; i++) begin : gb_64_b
    bit_p #(.W(64), .P(i)) b (.d(s_64_b[i]), .o(b_64_b));
  end
  logic [64:0] s_65_b;
  wire [64:0] b_65_b;
  for (genvar i = 0; i < 65; i++) begin : gb_65_b
    bit_p #(.W(65), .P(i)) b (.d(s_65_b[i]), .o(b_65_b));
  end
  logic [127:0] s_128_b;
  wire [127:0] b_128_b;
  for (genvar i = 0; i < 128; i++) begin : gb_128_b
    bit_p #(.W(128), .P(i)) b (.d(s_128_b[i]), .o(b_128_b));
  end
  logic [128:0] s_129_b;
  wire [128:0] b_129_b;
  for (genvar i = 0; i < 129; i++) begin : gb_129_b
    bit_p #(.W(129), .P(i)) b (.d(s_129_b[i]), .o(b_129_b));
  end
  logic [299:0] s_300_b;
  wire [299:0] b_300_b;
  for (genvar i = 0; i < 300; i++) begin : gb_300_b
    bit_p #(.W(300), .P(i)) b (.d(s_300_b[i]), .o(b_300_b));
  end
  logic [63:0] r;
  function automatic logic [63:0] next();
    r = r * 64'd6364136223846793005 + 64'd1442695040888963407;
    return r ^ (r >> 29);
  endfunction
  // One call of next() per statement: the order in which operands of one
  // expression are evaluated is open.
  function automatic logic [319:0] word5();
    logic [319:0] w = 0;
    for (int j = 0; j < 5; j++) w = w << 64 | next();
    return w;
  endfunction
  task fill(int mode);
    for (int i = 0; i < 1; i++) begin
      s_1_1[i] = mode == 4 ? '1 : mode == 5 ? '0 : 1'(word5());
      if (mode == 3 && i % 3 == 1) s_1_1[i][0] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_1_1[i] = 'z;
    end
    for (int i = 0; i < 32; i++) begin
      s_32_1[i] = mode == 4 ? '1 : mode == 5 ? '0 : 1'(word5());
      if (mode == 3 && i % 3 == 1) s_32_1[i][0] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_32_1[i] = 'z;
    end
    for (int i = 0; i < 7; i++) begin
      s_32_5[i] = mode == 4 ? '1 : mode == 5 ? '0 : 5'(word5());
      if (mode == 3 && i % 3 == 1) s_32_5[i][2] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_32_5[i] = 'z;
    end
    for (int i = 0; i < 33; i++) begin
      s_33_1[i] = mode == 4 ? '1 : mode == 5 ? '0 : 1'(word5());
      if (mode == 3 && i % 3 == 1) s_33_1[i][0] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_33_1[i] = 'z;
    end
    for (int i = 0; i < 7; i++) begin
      s_33_5[i] = mode == 4 ? '1 : mode == 5 ? '0 : 5'(word5());
      if (mode == 3 && i % 3 == 1) s_33_5[i][2] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_33_5[i] = 'z;
    end
    for (int i = 0; i < 1; i++) begin
      s_33_33[i] = mode == 4 ? '1 : mode == 5 ? '0 : 33'(word5());
      if (mode == 3 && i % 3 == 1) s_33_33[i][16] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_33_33[i] = 'z;
    end
    for (int i = 0; i < 64; i++) begin
      s_64_1[i] = mode == 4 ? '1 : mode == 5 ? '0 : 1'(word5());
      if (mode == 3 && i % 3 == 1) s_64_1[i][0] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_64_1[i] = 'z;
    end
    for (int i = 0; i < 13; i++) begin
      s_64_5[i] = mode == 4 ? '1 : mode == 5 ? '0 : 5'(word5());
      if (mode == 3 && i % 3 == 1) s_64_5[i][2] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_64_5[i] = 'z;
    end
    for (int i = 0; i < 2; i++) begin
      s_64_33[i] = mode == 4 ? '1 : mode == 5 ? '0 : 33'(word5());
      if (mode == 3 && i % 3 == 1) s_64_33[i][16] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_64_33[i] = 'z;
    end
    for (int i = 0; i < 1; i++) begin
      s_64_64[i] = mode == 4 ? '1 : mode == 5 ? '0 : 64'(word5());
      if (mode == 3 && i % 3 == 1) s_64_64[i][31] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_64_64[i] = 'z;
    end
    for (int i = 0; i < 65; i++) begin
      s_65_1[i] = mode == 4 ? '1 : mode == 5 ? '0 : 1'(word5());
      if (mode == 3 && i % 3 == 1) s_65_1[i][0] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_65_1[i] = 'z;
    end
    for (int i = 0; i < 13; i++) begin
      s_65_5[i] = mode == 4 ? '1 : mode == 5 ? '0 : 5'(word5());
      if (mode == 3 && i % 3 == 1) s_65_5[i][2] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_65_5[i] = 'z;
    end
    for (int i = 0; i < 2; i++) begin
      s_65_33[i] = mode == 4 ? '1 : mode == 5 ? '0 : 33'(word5());
      if (mode == 3 && i % 3 == 1) s_65_33[i][16] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_65_33[i] = 'z;
    end
    for (int i = 0; i < 2; i++) begin
      s_65_64[i] = mode == 4 ? '1 : mode == 5 ? '0 : 64'(word5());
      if (mode == 3 && i % 3 == 1) s_65_64[i][31] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_65_64[i] = 'z;
    end
    for (int i = 0; i < 1; i++) begin
      s_65_65[i] = mode == 4 ? '1 : mode == 5 ? '0 : 65'(word5());
      if (mode == 3 && i % 3 == 1) s_65_65[i][32] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_65_65[i] = 'z;
    end
    for (int i = 0; i < 128; i++) begin
      s_128_1[i] = mode == 4 ? '1 : mode == 5 ? '0 : 1'(word5());
      if (mode == 3 && i % 3 == 1) s_128_1[i][0] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_128_1[i] = 'z;
    end
    for (int i = 0; i < 26; i++) begin
      s_128_5[i] = mode == 4 ? '1 : mode == 5 ? '0 : 5'(word5());
      if (mode == 3 && i % 3 == 1) s_128_5[i][2] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_128_5[i] = 'z;
    end
    for (int i = 0; i < 4; i++) begin
      s_128_33[i] = mode == 4 ? '1 : mode == 5 ? '0 : 33'(word5());
      if (mode == 3 && i % 3 == 1) s_128_33[i][16] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_128_33[i] = 'z;
    end
    for (int i = 0; i < 2; i++) begin
      s_128_64[i] = mode == 4 ? '1 : mode == 5 ? '0 : 64'(word5());
      if (mode == 3 && i % 3 == 1) s_128_64[i][31] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_128_64[i] = 'z;
    end
    for (int i = 0; i < 2; i++) begin
      s_128_65[i] = mode == 4 ? '1 : mode == 5 ? '0 : 65'(word5());
      if (mode == 3 && i % 3 == 1) s_128_65[i][32] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_128_65[i] = 'z;
    end
    for (int i = 0; i < 129; i++) begin
      s_129_1[i] = mode == 4 ? '1 : mode == 5 ? '0 : 1'(word5());
      if (mode == 3 && i % 3 == 1) s_129_1[i][0] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_129_1[i] = 'z;
    end
    for (int i = 0; i < 26; i++) begin
      s_129_5[i] = mode == 4 ? '1 : mode == 5 ? '0 : 5'(word5());
      if (mode == 3 && i % 3 == 1) s_129_5[i][2] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_129_5[i] = 'z;
    end
    for (int i = 0; i < 4; i++) begin
      s_129_33[i] = mode == 4 ? '1 : mode == 5 ? '0 : 33'(word5());
      if (mode == 3 && i % 3 == 1) s_129_33[i][16] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_129_33[i] = 'z;
    end
    for (int i = 0; i < 3; i++) begin
      s_129_64[i] = mode == 4 ? '1 : mode == 5 ? '0 : 64'(word5());
      if (mode == 3 && i % 3 == 1) s_129_64[i][31] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_129_64[i] = 'z;
    end
    for (int i = 0; i < 2; i++) begin
      s_129_65[i] = mode == 4 ? '1 : mode == 5 ? '0 : 65'(word5());
      if (mode == 3 && i % 3 == 1) s_129_65[i][32] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_129_65[i] = 'z;
    end
    for (int i = 0; i < 1; i++) begin
      s_129_129[i] = mode == 4 ? '1 : mode == 5 ? '0 : 129'(word5());
      if (mode == 3 && i % 3 == 1) s_129_129[i][64] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_129_129[i] = 'z;
    end
    for (int i = 0; i < 300; i++) begin
      s_300_1[i] = mode == 4 ? '1 : mode == 5 ? '0 : 1'(word5());
      if (mode == 3 && i % 3 == 1) s_300_1[i][0] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_300_1[i] = 'z;
    end
    for (int i = 0; i < 60; i++) begin
      s_300_5[i] = mode == 4 ? '1 : mode == 5 ? '0 : 5'(word5());
      if (mode == 3 && i % 3 == 1) s_300_5[i][2] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_300_5[i] = 'z;
    end
    for (int i = 0; i < 10; i++) begin
      s_300_33[i] = mode == 4 ? '1 : mode == 5 ? '0 : 33'(word5());
      if (mode == 3 && i % 3 == 1) s_300_33[i][16] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_300_33[i] = 'z;
    end
    for (int i = 0; i < 5; i++) begin
      s_300_64[i] = mode == 4 ? '1 : mode == 5 ? '0 : 64'(word5());
      if (mode == 3 && i % 3 == 1) s_300_64[i][31] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_300_64[i] = 'z;
    end
    for (int i = 0; i < 5; i++) begin
      s_300_65[i] = mode == 4 ? '1 : mode == 5 ? '0 : 65'(word5());
      if (mode == 3 && i % 3 == 1) s_300_65[i][32] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_300_65[i] = 'z;
    end
    for (int i = 0; i < 3; i++) begin
      s_300_129[i] = mode == 4 ? '1 : mode == 5 ? '0 : 129'(word5());
      if (mode == 3 && i % 3 == 1) s_300_129[i][64] = 1'bx;
      if (mode == 3 && i % 3 == 2) s_300_129[i] = 'z;
    end
    s_1_b = mode == 4 ? '1 : mode == 5 ? '0 : 1'(word5());
    if (mode == 3) s_1_b[0] = 1'bx;
    if (mode == 3) s_1_b[0] = 1'bz;
    s_32_b = mode == 4 ? '1 : mode == 5 ? '0 : 32'(word5());
    if (mode == 3) s_32_b[31] = 1'bx;
    if (mode == 3) s_32_b[0] = 1'bz;
    s_33_b = mode == 4 ? '1 : mode == 5 ? '0 : 33'(word5());
    if (mode == 3) s_33_b[32] = 1'bx;
    if (mode == 3) s_33_b[0] = 1'bz;
    s_64_b = mode == 4 ? '1 : mode == 5 ? '0 : 64'(word5());
    if (mode == 3) s_64_b[63] = 1'bx;
    if (mode == 3) s_64_b[0] = 1'bz;
    s_65_b = mode == 4 ? '1 : mode == 5 ? '0 : 65'(word5());
    if (mode == 3) s_65_b[64] = 1'bx;
    if (mode == 3) s_65_b[0] = 1'bz;
    s_128_b = mode == 4 ? '1 : mode == 5 ? '0 : 128'(word5());
    if (mode == 3) s_128_b[127] = 1'bx;
    if (mode == 3) s_128_b[0] = 1'bz;
    s_129_b = mode == 4 ? '1 : mode == 5 ? '0 : 129'(word5());
    if (mode == 3) s_129_b[128] = 1'bx;
    if (mode == 3) s_129_b[0] = 1'bz;
    s_300_b = mode == 4 ? '1 : mode == 5 ? '0 : 300'(word5());
    if (mode == 3) s_300_b[299] = 1'bx;
    if (mode == 3) s_300_b[0] = 1'bz;
  endtask
  task show(int step);
    $display("%0d 1_1 %h %h %h", step, u_1_1, p_1_1, g_1_1);
    $display("%0d 32_1 %h %h %h", step, u_32_1, p_32_1, g_32_1);
    $display("%0d 32_5 %h %h %h", step, u_32_5, p_32_5, g_32_5);
    $display("%0d 33_1 %h %h %h", step, u_33_1, p_33_1, g_33_1);
    $display("%0d 33_5 %h %h %h", step, u_33_5, p_33_5, g_33_5);
    $display("%0d 33_33 %h %h %h", step, u_33_33, p_33_33, g_33_33);
    $display("%0d 64_1 %h %h %h", step, u_64_1, p_64_1, g_64_1);
    $display("%0d 64_5 %h %h %h", step, u_64_5, p_64_5, g_64_5);
    $display("%0d 64_33 %h %h %h", step, u_64_33, p_64_33, g_64_33);
    $display("%0d 64_64 %h %h %h", step, u_64_64, p_64_64, g_64_64);
    $display("%0d 65_1 %h %h %h", step, u_65_1, p_65_1, g_65_1);
    $display("%0d 65_5 %h %h %h", step, u_65_5, p_65_5, g_65_5);
    $display("%0d 65_33 %h %h %h", step, u_65_33, p_65_33, g_65_33);
    $display("%0d 65_64 %h %h %h", step, u_65_64, p_65_64, g_65_64);
    $display("%0d 65_65 %h %h %h", step, u_65_65, p_65_65, g_65_65);
    $display("%0d 128_1 %h %h %h", step, u_128_1, p_128_1, g_128_1);
    $display("%0d 128_5 %h %h %h", step, u_128_5, p_128_5, g_128_5);
    $display("%0d 128_33 %h %h %h", step, u_128_33, p_128_33, g_128_33);
    $display("%0d 128_64 %h %h %h", step, u_128_64, p_128_64, g_128_64);
    $display("%0d 128_65 %h %h %h", step, u_128_65, p_128_65, g_128_65);
    $display("%0d 129_1 %h %h %h", step, u_129_1, p_129_1, g_129_1);
    $display("%0d 129_5 %h %h %h", step, u_129_5, p_129_5, g_129_5);
    $display("%0d 129_33 %h %h %h", step, u_129_33, p_129_33, g_129_33);
    $display("%0d 129_64 %h %h %h", step, u_129_64, p_129_64, g_129_64);
    $display("%0d 129_65 %h %h %h", step, u_129_65, p_129_65, g_129_65);
    $display("%0d 129_129 %h %h %h", step, u_129_129, p_129_129, g_129_129);
    $display("%0d 300_1 %h %h %h", step, u_300_1, p_300_1, g_300_1);
    $display("%0d 300_5 %h %h %h", step, u_300_5, p_300_5, g_300_5);
    $display("%0d 300_33 %h %h %h", step, u_300_33, p_300_33, g_300_33);
    $display("%0d 300_64 %h %h %h", step, u_300_64, p_300_64, g_300_64);
    $display("%0d 300_65 %h %h %h", step, u_300_65, p_300_65, g_300_65);
    $display("%0d 300_129 %h %h %h", step, u_300_129, p_300_129, g_300_129);
    $display("%0d 1_b %h", step, b_1_b);
    $display("%0d 32_b %h", step, b_32_b);
    $display("%0d 33_b %h", step, b_33_b);
    $display("%0d 64_b %h", step, b_64_b);
    $display("%0d 65_b %h", step, b_65_b);
    $display("%0d 128_b %h", step, b_128_b);
    $display("%0d 129_b %h", step, b_129_b);
    $display("%0d 300_b %h", step, b_300_b);
  endtask
  initial begin
    r = 64'd12345;
    fill(0);
    #1 show(1);
    fill(3);
    #1 show(2);
    fill(0);
    #1 show(3);
    fill(4);
    #1 show(4);
    $finish;
  end
endmodule
