// Generate-loop lanes: each iteration decodes a 2-bit code of `lt` and an 8-bit
// operand of `la` through wires of its own, and drives one bit of `neg` and
// nine bits of `lanes`. Two instances with other inputs; inputs start as x,
// change in some lanes, in all lanes, and to x and z.
`timescale 1ns / 1ps
module lane_row #(
    parameter int NL = 6
) (
    input  wire [2*NL-1:0] lt,
    input  wire [8*NL-1:0] la,
    output wire [NL*9-1:0] lanes,
    output wire [  NL-1:0] neg
);
  for (genvar c = 0; c < NL; c++) begin : gen_lane
    wire [1:0] t;
    wire [7:0] x;
    assign t = lt[c*2+:2];
    assign x = la[c*8+:8];
    assign neg[c] = t[0] && t[1];
    assign lanes[c*9+:9] = {9{t[0]}} & ({x[7], x} ^ {9{t[1]}});
  end
endmodule

module tb;
  logic [11:0] lt0, lt1;
  logic [47:0] la0, la1;
  wire  [53:0] lanes0, lanes1;
  wire  [ 5:0] neg0, neg1;

  lane_row u0 (
      .lt   (lt0),
      .la   (la0),
      .lanes(lanes0),
      .neg  (neg0)
  );
  lane_row u1 (
      .lt   (lt1),
      .la   (la1),
      .lanes(lanes1),
      .neg  (neg1)
  );

  task automatic show(input int step);
    $display("%0d u0 neg=%b lanes=%h", step, neg0, lanes0);
    $display("%0d u1 neg=%b lanes=%h", step, neg1, lanes1);
  endtask

  initial begin
    #1 show(0);
    lt0 = 12'b11_01_00_11_01_00;
    la0 = 48'h80_7f_01_ff_10_ef;
    lt1 = 12'b00_00_00_00_00_00;
    la1 = 48'h00_00_00_00_00_00;
    #1 show(1);
    lt0[3:2] = 2'b11;
    #1 show(2);
    la0[15:8] = 8'h55;
    lt1 = 12'b01_11_01_11_01_11;
    #1 show(3);
    lt0 = 12'b0x_1z_x1_z0_11_01;
    la0[47:40] = 8'bx01z_0101;
    #1 show(4);
    lt0 = 12'b01_01_01_01_01_01;
    la0 = 48'hff_fe_fd_fc_fb_fa;
    la1 = 48'h01_02_03_04_05_06;
    #1 show(5);
    $finish;
  end
endmodule
