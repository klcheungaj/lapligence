`timescale 1ns / 1ps
// Constant selects of members of unpacked-array cells: each reader waits on
// the bits it selects inside its cell, so a write of those bits re-evaluates
// it (IEEE 1800-2009 11.5.3, 10.3.2, 9.2.2.2.1). See readme.md.
module tb;
  typedef struct { logic [7:0] a; logic [7:0] b; } e_t;
  typedef struct { e_t in [16]; logic [7:0] c; } s_t;
  typedef struct { s_t o [2]; } t_t;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } p_t;
  typedef struct { p_t pk; logic [7:0] q; } f_t;
  typedef struct { f_t fin [4]; } u_t;
  s_t s;
  t_t t;
  u_t u;
  e_t arr [4];

  wire [3:0] ra   = s.in[1].a[3:0];
  wire [3:0] rb   = s.in[1].b[7:4];
  wire       rbit = s.in[2].a[6];
  wire [1:0] rip  = s.in[3].b[2 +: 2];
  wire [7:0] rw   = s.in[1].a;
  wire [3:0] rt   = t.o[1].in[2].b[5:2];
  wire [3:0] rpk  = u.fin[1].pk.lo;
  wire [1:0] rhi  = u.fin[2].pk.hi[3:2];
  wire [3:0] rarr = arr[1].a[3:0];
  logic [3:0] ca;
  logic [3:0] star;
  always_comb ca = s.in[1].a[7:4];
  always @* star = s.in[2].b[3:0];

  task automatic show(input int step);
    $display("%0d ra=%h rb=%h rbit=%b rip=%b rw=%h rt=%h rpk=%h rhi=%b rarr=%h ca=%h star=%h",
             step, ra, rb, rbit, rip, rw, rt, rpk, rhi, rarr, ca, star);
  endtask

  initial begin
    for (int k = 0; k < 4; k++) begin
      s.in[k].a = 8'h00;
      s.in[k].b = 8'h00;
      u.fin[k].pk = 8'h00;
      arr[k].a = 8'h00;
    end
    t.o[1].in[2].b = 8'h00;
    #1 show(1);
    s.in[1].a[3:0] = 4'h9;
    #1 show(2);
    s.in[1].b[7:4] = 4'h7;
    #1 show(3);
    s.in[1].a[7:4] = 4'h5;
    #1 show(4);
    s.in[2].a[6] = 1'b1;
    #1 show(5);
    s.in[3].b[3:2] = 2'b11;
    #1 show(6);
    t.o[1].in[2].b[5:2] = 4'ha;
    #1 show(7);
    u.fin[1].pk.lo = 4'h6;
    u.fin[2].pk.hi[3:2] = 2'b10;
    #1 show(8);
    arr[1].a[3:0] = 4'hc;
    #1 show(9);
    s.in[2].b[3:0] = 4'he;
    #1 show(10);
    s.in[1].b[3:0] = 4'h3;
    s.in[2].a[5:0] = 6'h3f;
    #1 show(11);
    $finish;
  end
endmodule
