// A net read with %v shows its driver's strength; a plain driven net beside
// it reads the same value.
module tb;
  reg a, en;
  wire s;
  assign s = a;
  wire c;
  assign c = en ? a : 1'bz;
  wire plain;
  assign plain = a;
  initial begin
    a = 1'b0;
    en = 1'b0;
    #1 $display("%v %v %b", s, c, plain);
    a = 1'b1;
    en = 1'b1;
    #1 $display("%v %v %b", s, c, plain);
    a = 1'bx;
    #1 $display("%v %v %b", s, c, plain);
    $finish;
  end
endmodule
