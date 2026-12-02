// Widths, signs and selects of narrow expressions at the edges of the native
// lowering: one-bit and 64-bit operands, mixed signs, shift counts at and past
// the width, selects of a vector wider than a word by constant and run-time
// indices inside and outside it, division by a constant and by a variable
// zero, an expression deeper than one native tree, and conversions on
// assignment (see readme.md).
module tb;
  logic u1; logic signed s1;
  logic [30:0] u31; logic signed [31:0] s32; logic [32:0] u33;
  logic [62:0] u63; logic signed [63:0] s64; logic [63:0] u64;
  logic [99:0] wide;
  logic [7:0] idx; logic signed [7:0] sidx;
  logic [5:0] t [40];
  logic [11:0] sum;
  int i; byte by; shortint sh; longint li; bit [4:0] b5;
  initial begin
    u1 = 1'b1; s1 = 1'b1; u31 = 31'h7fff_fff0; s32 = 32'h8000_0001; u33 = 33'h1_0000_0003;
    u63 = 63'h7fff_ffff_ffff_fffe; s64 = 64'h8000_0000_0000_0000; u64 = 64'hffff_ffff_ffff_ffff;
    // 11.8.1: signed only if every operand is; 11.6.1: the widest operand.
    $display("signs: %h %h %h %h", s1 + s32, u1 + s32, s32 + u33, s64 + s1);
    $display("order: %b %b %b %b %b", s32 < s1, s32 < u1, s64 < 64'sd0, u64 > s64, s1 == s64[63]);
    $display("edges: %h %h %h %h", -s64, u64 + 64'd1, u63 * 63'd2, s64 >>> 63);
    // 11.4.10: the right operand is unsigned; vacated bits are zero, or the
    // sign bit for >>> of a signed operand.
    idx = 8'd64; sidx = -8'sd1;
    $display("shift: %h %h %h %h %h", u64 >> idx, u64 << 63, s64 >>> idx, s32 >>> sidx, u31 << sidx);
    $display("shift: %h %h %h", u64 >> 6'd63, s32 >>> 31, s32 <<< 1);
    // Selects of a vector wider than a word.
    wide = 100'hf_edcb_a987_6543_2100_1234_5678;
    $display("part: %h %h %h %h", wide[67:60], wide[63:0], wide[99:36], wide[64:64]);
    idx = 8'd60;
    $display("index: %b %h %h", wide[idx], wide[idx +: 8], wide[idx -: 8]);
    idx = 8'd96;
    $display("index: %b %h %h", wide[idx], wide[idx +: 8], wide[idx -: 8]);
    idx = 8'd100;
    $display("index: %b %h %h", wide[idx], wide[idx +: 8], wide[idx -: 8]);
    $display("index: %b %h %b", wide[sidx], u64[sidx +: 4], u64[idx]);
    wide[70] = 1'bx;
    $display("part: %h %h %b", wide[67:60], wide[71:64], wide[idx - 8'd30]);
    // Division: by a constant, and by a variable that is zero (11.4.2: X).
    idx = 8'd0;
    $display("divide: %h %h %h %h", u64 / 64'd10, u64 % 64'd10, u31 / idx, s32 % 32'sd7);
    // One expression of forty operands.
    for (i = 0; i < 40; i++) t[i] = 6'(i * 5 + 3);
    sum = t[0] + t[1] + t[2] + t[3] + t[4] + t[5] + t[6] + t[7] + t[8] + t[9]
        + t[10] + t[11] + t[12] + t[13] + t[14] + t[15] + t[16] + t[17] + t[18] + t[19]
        + t[20] + t[21] + t[22] + t[23] + t[24] + t[25] + t[26] + t[27] + t[28] + t[29]
        + t[30] + t[31] + t[32] + t[33] + t[34] + t[35] + t[36] + t[37] + t[38] + t[39];
    $display("sum: %0d", sum);
    $display("chain: %0d", u1 ? (s1 ? (u31[0] ? 3'd1 : (u33[0] ? 3'd2 : 3'd3)) : 3'd4) : 3'd5);
    // Assignments convert to the target: truncation, extension by the
    // source's sign (10.7), X and Z to 0 in two-state targets (6.11.2).
    by = s32[7:0]; sh = by; li = s32; i = u33; b5 = 5'b1x0z1;
    $display("assign: %0d %0d %0d %0d %b", by, sh, li, i, b5);
    by = 8'sh80; i = by; li = by + 9'sd1; sh = u1 + s1;
    $display("assign: %0d %0d %0d", i, li, sh);
    $finish;
  end
endmodule
