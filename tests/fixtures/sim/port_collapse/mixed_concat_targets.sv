// Continuous assignments whose concatenated target mixes bits that a port
// merge aliases (A21-D5: an output formal connected to a select, or a net
// whose select or concatenation feeds an input) with ordinary nets,
// variables, selects, resolved nets and net-array cells, nested, delayed, in
// a generate loop and with a selected right-hand side.
`timescale 1ns/1ns
module split(input wire [7:0] d, output wire hi, output wire [2:0] mid);
  wire [3:0] lo;
  assign {hi, mid, lo} = d;
endmodule

module gen_parent(input wire [1:0][7:0] d, output wire [1:0] hi,
                  output wire [1:0][2:0] mid);
  for (genvar s = 0; s < 2; s++) begin : gen_c
    split u(.d(d[s]), .hi(hi[s]), .mid(mid[s]));
  end
endmodule

module nested(input wire [5:0] d, output wire a, output wire [1:0] b);
  wire p;
  logic [1:0] v;
  assign {{a, p}, {v, b}} = d;
endmodule

module selects(input wire [3:0] d, output wire [1:0] o);
  wire [3:0] w;
  assign {o[1], w[2:1], o[0]} = d;
  assign w[3] = 1'b1;
  assign w[0] = 1'b0;
endmodule

module resolved(input wire [2:0] d, output wire o);
  wire [1:0] t;
  assign {o, t} = d;
  assign t = 2'bz1;
endmodule

module delayed(input wire [2:0] d, output wire o);
  wire [1:0] q;
  assign #2 {o, q} = d;
endmodule

module array_cell(input wire [2:0] d, output wire o);
  wire [1:0] na [0:1];
  assign {o, na[1]} = d;
  assign na[0] = 2'b10;
endmodule

module invert(input wire [1:0] x, output wire [1:0] y);
  assign y = ~x;
endmodule

module drives_select(input wire [4:0] d, output wire [1:0] y);
  wire [3:0] c;
  wire k;
  assign {k, c} = d;
  invert g(.x(c[2:1]), .y(y));
endmodule

module invert4(input wire [3:0] x, output wire [3:0] y);
  assign y = ~x;
endmodule

module drives_concat(input wire [4:0] d, output wire [3:0] y);
  wire [2:0] g;
  wire k, q;
  assign {k, g, q} = d;
  invert4 i(.x({g, q}), .y(y));
endmodule

module rhs_select(input wire [7:0] d, output wire o);
  wire [3:0] r;
  assign {o, r} = d[4:0];
endmodule

module tb;
  logic [7:0] d8;
  wire [1:0] hi;
  wire [5:0] mid;
  split u0(.d(d8), .hi(hi[0]), .mid(mid[2:0]));
  assign hi[1] = 1'b0;
  assign mid[5:3] = 3'b000;

  logic [1:0][7:0] dg;
  wire [1:0] ghi;
  wire [1:0][2:0] gmid;
  gen_parent u1(.d(dg), .hi(ghi), .mid(gmid));

  logic [5:0] d6;
  wire [3:0] nab;
  nested u2(.d(d6), .a(nab[3]), .b(nab[1:0]));
  assign nab[2] = 1'b1;

  logic [3:0] d4;
  wire [3:0] so;
  selects u3(.d(d4), .o(so[2:1]));
  assign so[3] = 1'b0;
  assign so[0] = 1'b1;

  logic [2:0] d3;
  wire [1:0] ro;
  resolved u4(.d(d3), .o(ro[1]));
  assign ro[0] = 1'b0;
  wire [1:0] dlo;
  delayed u5(.d(d3), .o(dlo[0]));
  assign dlo[1] = 1'b1;
  wire [1:0] ao;
  array_cell u6(.d(d3), .o(ao[1]));
  assign ao[0] = 1'b0;

  logic [4:0] d5;
  wire [1:0] y;
  drives_select u7(.d(d5), .y(y));

  wire [3:0] cy;
  drives_concat u9(.d(d5), .y(cy));

  wire [1:0] to;
  rhs_select u8(.d(d8), .o(to[1]));
  assign to[0] = 1'b0;

  task automatic show(input string label);
    $display("%s split: hi=%b mid=%b lo=%b", label, hi, mid, u0.lo);
    $display("%s generate: hi=%b mid=%b lo0=%b lo1=%b", label, ghi, gmid,
             u1.gen_c[0].u.lo, u1.gen_c[1].u.lo);
    $display("%s nested: nab=%b p=%b v=%b", label, nab, u2.p, u2.v);
    $display("%s selects: so=%b w=%b", label, so, u3.w);
    $display("%s resolved: ro=%b t=%b", label, ro, u4.t);
    $display("%s delayed: dlo=%b q=%b", label, dlo, u5.q);
    $display("%s array cell: ao=%b na1=%b na0=%b", label, ao, u6.na[1], u6.na[0]);
    $display("%s input select: c=%b k=%b y=%b", label, u7.c, u7.k, y);
    $display("%s input concat: g=%b q=%b k=%b y=%b", label, u9.g, u9.q, u9.k, cy);
    $display("%s rhs select: to=%b r=%b", label, to, u8.r);
  endtask

  initial begin
    d8 = 8'hB5;
    dg = {8'h4A, 8'hB5};
    d6 = 6'b101101;
    d4 = 4'b1001;
    d3 = 3'b110;
    d5 = 5'b10110;
    #1 show("t1");
    #2 show("t3");
    d8 = 8'h4A;
    dg = {8'hB5, 8'h4A};
    d6 = 6'b010010;
    d4 = 4'b0110;
    d3 = 3'b011;
    d5 = 5'b01001;
    #1 show("t4");
    #2 show("t6");
    $finish;
  end
endmodule
