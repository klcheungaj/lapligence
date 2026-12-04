// A process sensitive to some bits of a vector runs when one of those bits
// changes and stays asleep when only other bits change, whether the vector
// is a net written whole by its continuous assignment or a variable written
// whole or in part, and for x and z bits alike.
module tb;
  reg [7:0] src;
  wire [7:0] v;
  assign v = src;
  logic [129:0] r;
  always_comb if ($time > 0) $display("%0d comb v[3:0]=%b", $time, v[3:0]);
  always_comb if ($time > 0) $display("%0d comb r[65:64]=%b r[129]=%b", $time, r[65:64], r[129]);
  always @(v[7:6]) if ($time > 0) $display("%0d event v[7:6]=%b", $time, v[7:6]);
  initial begin
    src = 8'h00;
    r = '0;
    #1 src = 8'h10;
    #1 src = 8'h13;
    #1 src = 8'h53;
    #1 src = 8'b0101_0z11;
    #1 src = 8'b0101_0x11;
    #1 src = 8'bx101_0x11;
    #1 r[3:0] = 4'hf;
    #1 r[64] = 1'b1;
    #1 r = r ^ (130'b1 << 100);
    #1 r[63:0] = '1;
    #1 r[129] = 1'bx;
    #1 r[66] = 1'bz;
    #1 $finish;
  end
endmodule
