`timescale 1ns / 1ps
// Two continuous assignments to overlapping constant selects of one member
// of an unpacked-array cell (`a[3:0]` and `a[5:2]` share bits 3:2): an error
// (IEEE 1800-2009 6.5). See readme.md.
module tb;
  typedef struct { logic [7:0] a; logic [7:0] b; } e_t;
  typedef struct { e_t in [16]; logic [7:0] c; } s_t;
  s_t s;
  logic [7:0] x = 8'h34;
  logic [7:0] z = 8'hf1;

  assign s.in[1].a[3:0] = x[3:0];
  assign s.in[1].a[5:2] = z[3:0];

  initial begin
    #1 $display("%h", s.in[1].a);
    $finish;
  end
endmodule
