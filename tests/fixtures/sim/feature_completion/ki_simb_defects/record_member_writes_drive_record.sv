`timescale 1ns / 1ps
// Unpacked records written member by member, through an element select of a
// member array or of a record array, by continuous and procedural
// assignments: each write drives its record (IEEE 1800-2009 7.2, 10.3,
// 10.4), so lint reports no record as read without a driver. See readme.md.
module tb;
  typedef struct { logic [7:0] a; logic [7:0] b; } e_t;
  typedef struct { e_t in [4]; logic [7:0] c; } s_t;
  typedef struct { s_t o [2]; } t_t;
  s_t sp;
  s_t sc;
  t_t tn;
  e_t rq [4];
  logic [7:0] x = 8'h3c;

  assign sc.in[0].a[3:0] = x[3:0];
  assign sc.in[0].b = x;
  assign tn.o[1].in[2].a[7:4] = x[7:4];

  initial begin
    sp.in[1].a[3:0] = 4'h9;
    sp.in[1].b = 8'h12;
    rq[2].a[7:4] = 4'h7;
    #1 $display("%h %h %h %h %h %h", sp.in[1].a, sp.in[1].b, sc.in[0].a, sc.in[0].b,
                tn.o[1].in[2].a, rq[2].a);
    $finish;
  end
endmodule
