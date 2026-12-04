`timescale 1ns/1ns
// Force and release of a variable a continuous assignment drives (v), of a
// member's input (a) and of a net a member drives (n), with readers behind
// each.
module tb;
  logic a, b;
  logic v;
  assign v = a & b;
  wire n = a | b;
  logic w;
  assign w = ~v;
  wire m = n ^ v;

  initial begin
    a = 1'b0; b = 1'b1;
    #1 $display("%0t a=%b b=%b v=%b w=%b n=%b m=%b", $time, a, b, v, w, n, m);
    force v = 1'b1;
    #0 $display("%0t forced v: v=%b w=%b m=%b", $time, v, w, m);
    a = 1'b1;
    #1 $display("%0t a=%b b=%b v=%b w=%b n=%b m=%b", $time, a, b, v, w, n, m);
    b = 1'b0;
    #1 $display("%0t a=%b b=%b v=%b w=%b n=%b m=%b", $time, a, b, v, w, n, m);
    release v;
    $display("%0t released v: v=%b", $time, v);
    #0 $display("%0t after release: v=%b w=%b m=%b", $time, v, w, m);
    force a = 1'b0;
    #1 $display("%0t forced a: a=%b v=%b w=%b n=%b m=%b", $time, a, v, w, n, m);
    b = 1'b1;
    #1 $display("%0t a=%b b=%b v=%b w=%b n=%b m=%b", $time, a, b, v, w, n, m);
    release a;
    #1 $display("%0t released a: a=%b v=%b w=%b n=%b m=%b", $time, a, v, w, n, m);
    a = 1'b1;
    #1 $display("%0t a=%b b=%b v=%b w=%b n=%b m=%b", $time, a, b, v, w, n, m);
    force n = 1'b0;
    #1 $display("%0t forced n: n=%b m=%b", $time, n, m);
    b = 1'b1; a = 1'b0;
    #1 $display("%0t a=%b b=%b v=%b n=%b m=%b", $time, a, b, v, n, m);
    release n;
    #0 $display("%0t released n: n=%b m=%b", $time, n, m);
    #1 $finish;
  end
endmodule
