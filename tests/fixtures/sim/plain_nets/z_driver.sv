// A net whose only driver is one continuous assignment takes that driver's
// value, z included, and a port that merges with it shows the same value.
module sink(input wire i, output wire o);
  assign o = i;
endmodule
module tb;
  reg en, d;
  wire w;
  assign w = en ? d : 1'bz;
  wire [3:0] v = en ? {d, d, 2'b01} : 4'bzz10;
  wire o;
  sink u(.i(w), .o(o));
  always @(w) if ($time > 0) $display("%0d change w=%b", $time, w);
  initial begin
    en = 1'b0;
    d = 1'b0;
    #1 $display("1 w=%b o=%b u.i=%b v=%b z=%b", w, o, u.i, v, w === 1'bz);
    en = 1'b1;
    d = 1'b1;
    #1 $display("2 w=%b o=%b u.i=%b v=%b z=%b", w, o, u.i, v, w === 1'bz);
    d = 1'bx;
    #1 $display("3 w=%b o=%b u.i=%b v=%b z=%b", w, o, u.i, v, w === 1'bz);
    en = 1'b0;
    #1 $display("4 w=%b o=%b u.i=%b v=%b z=%b", w, o, u.i, v, w === 1'bz);
    d = 1'bz;
    en = 1'b1;
    #1 $display("5 w=%b o=%b u.i=%b v=%b z=%b", w, o, u.i, v, w === 1'bz);
    $finish;
  end
endmodule
