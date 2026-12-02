`timescale 1ns / 1ps
// Continuous assignments to disjoint constant selects of members of one
// unpacked-array cell drive different bits, so none conflicts with another
// (IEEE 1800-2009 6.5, 11.5.3); a procedural assignment to other bits of the
// same member is legal too. See readme.md.
module tb;
  typedef struct { logic [7:0] a; logic [7:0] b; } e_t;
  typedef struct { e_t in [16]; logic [7:0] c; } s_t;
  typedef struct { s_t o [2]; } t_t;
  s_t s;
  t_t t;
  logic [7:0] x = 8'h34;
  logic [7:0] z = 8'hf1;

  assign s.in[1].a[3:0] = x[3:0];
  assign s.in[1].b[3:0] = z[7:4];
  assign s.in[1].b[7:4] = z[3:0];
  assign s.in[2].a[6] = x[7];
  assign t.o[0].in[3].b[1] = x[1];
  assign t.o[0].in[3].b[0] = z[0];

  initial begin
    s.in[1].a[7:4] = 4'h5;
    #1 $display("%h %h %h %b", s.in[1].a, s.in[1].b, s.in[2].a, t.o[0].in[3].b[1:0]);
    x = 8'hc6;
    z = 8'h2e;
    #1 $display("%h %h %h %b", s.in[1].a, s.in[1].b, s.in[2].a, t.o[0].in[3].b[1:0]);
    $finish;
  end
endmodule
