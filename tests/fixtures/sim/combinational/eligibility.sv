`timescale 1ns/1ns
// Five processes are combinational members (m1 to m5). The others keep an
// effect or a delay of their own and stay ordinary processes: every one of
// them still computes its value.
program prog;
  logic q;
  assign q = tb.a;
  initial begin
    repeat (3) begin
      #6 $display("%0t q=%b", $time, q);
      #4;
    end
  end
endprogram

module tb;
  logic a;
  function logic invert(input logic v);
    invert = ~v;
  endfunction

  wire m1 = ~a;
  logic m2, m3, m4;
  wire m5;
  always_comb m2 = a;
  always @* m3 = ~a;
  always_latch if (a) m4 = a;
  not (m5, a);

  wire d1;
  wire #2 d2;
  logic d3, d4, d5;
  assign #1 d1 = a;
  assign d2 = a;
  always @* d3 <= a;
  always @* begin
    d4 = a;
    $display("eval a=%b", a);
  end
  always_comb d5 = invert(a);
  prog p();

  initial begin
    a = 1'b0;
    #10 a = 1'b1;
    #10 a = 1'b0;
  end
  initial begin
    repeat (3) begin
      #5 $display("%0t m=%b %b %b %b %b d=%b %b %b %b %b",
                  $time, m1, m2, m3, m4, m5, d1, d2, d3, d4, d5);
      #5;
    end
    $finish;
  end
endmodule
