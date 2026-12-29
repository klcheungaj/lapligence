// llg-test-fixture: combinational members against waiters on their input
// (decision T1-D15). Expected output and its derivation: readme.md.
`timescale 1ns/1ns
module stage (
    input logic i,
    output logic o
);
  logic m;
  assign m = ~i;  // inverts: a plain copy is read at its source (T1-D20)
  always_comb o = ~m;
endmodule

module tb;
  logic a;
  logic en = 1'b1;
  logic zc, zs, zl;
  logic [2:0] seen_before, seen_after;
  logic seen_far;
  // Declared before the logic it reads.
  always @(a) seen_before = {zc, zs, zl};
  always_comb zc = ~a;
  always @* zs = ~a;
  always_latch if (en) zl = ~a;
  // Declared after it.
  always @(a) seen_after = {zc, zs, zl};
  // The far end of two instances, each an assignment and a procedure.
  wire o1, o2;
  stage s1 (.i(a), .o(o1));
  stage s2 (.i(o1), .o(o2));
  always @(a) seen_far = o2;

  initial begin
    a = 1'b0;
    #2 a = 1'b1;
    #2 a = 1'b0;
    #2 a = 1'b1;
    #6 $finish;
  end
  initial begin
    #8 a <= 1'b0;
    #2 a <= 1'b1;
  end
  initial begin
    #3;
    forever begin
      $display("%0t a=%b before=%b after=%b far=%b", $time, a, seen_before, seen_after, seen_far);
      #2;
    end
  end
endmodule
