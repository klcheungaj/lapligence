// A second driver anywhere keeps a net resolved: an output port of a child,
// a continuous assignment in another instance through a hierarchical name,
// a gate and a switch. Each value is the resolution of all drivers.
module drv(output wire o);
  reg r;
  assign o = r;
  initial begin
    r = 1'bz;
    #2 r = 1'b1;
  end
endmodule
module other;
  assign tb.h = tb.en ? 1'b0 : 1'bz;
endmodule
module tb;
  reg a, en;
  wire w;
  assign w = a;
  drv u(.o(w));
  wire h;
  assign h = a;
  other x();
  wire g;
  assign g = a;
  bufif1 b0(g, 1'b1, en);
  wire t1, t2;
  assign t1 = a;
  tran sw(t1, t2);
  wire single;
  assign single = a;
  initial begin
    a = 1'b0;
    en = 1'b0;
    #1 $display("1 w=%b h=%b g=%b t1=%b t2=%b single=%b", w, h, g, t1, t2, single);
    en = 1'b1;
    #2 $display("3 w=%b h=%b g=%b t1=%b t2=%b single=%b", w, h, g, t1, t2, single);
    a = 1'b1;
    #1 $display("4 w=%b h=%b g=%b t1=%b t2=%b single=%b", w, h, g, t1, t2, single);
    $finish;
  end
endmodule
