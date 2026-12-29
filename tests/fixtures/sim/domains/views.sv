// Clock domain members that read net alias views: ports bound to a constant
// select or a concatenation of nets, whose formals read the nets' bits, and
// one bound to a net-array element. One kind of writer changes each view's
// nets now and then: a continuous assignment, another instance's output
// port, gates, a net of two drivers, a net delay, a force and release of the
// nets and of the view itself. The members copy what they read, so most of
// their turns are idle.
`timescale 1ns / 1ns
module take #(parameter int W = 4) (input bit clk, input wire [W-1:0] d,
                                    output logic [W-1:0] q);
  always @(posedge clk) q <= d;
endmodule

module drive (input logic [3:0] v, output wire [3:0] o);
  assign o = v;
endmodule

module tb;
  bit clk;
  logic [3:0] a, b, s, v0, v1;
  logic en0, en1, ga, gb;
  wire [7:0] bus;
  wire [7:0] ported;
  wire [2:0] gates;
  wire [7:0] shared;
  wire [7:0] #2 slow;
  wire [3:0] cells [0:1];
  wire [1:0] lo, hi;
  wire [7:0] forced;
  wire [7:0] viewed;
  logic [3:0] q_bus, q_port, q_shared, q_slow, q_cell, q_cat, q_forced, q_viewed;
  logic [1:0] q_gate;

  assign bus = {4'h0, a};
  drive u_drive (.v(b), .o(ported[5:2]));
  and g_and (gates[0], ga, gb);
  buf g_buf (gates[1], ga);
  assign gates[2] = 1'b0;
  assign shared = en0 ? {4'h0, v0} : 8'hzz;
  assign shared = en1 ? {4'h0, v1} : 8'hzz;
  assign slow = {4'h0, s};
  assign cells[0] = a;
  assign cells[1] = a ^ b;
  assign lo = a[1:0];
  assign hi = b[3:2];
  assign forced = {4'h0, b};
  assign viewed = {a, b};

  take t_bus (.clk(clk), .d(bus[3:0]), .q(q_bus));
  take t_port (.clk(clk), .d(ported[5:2]), .q(q_port));
  take #(2) t_gate (.clk(clk), .d(gates[1:0]), .q(q_gate));
  take t_shared (.clk(clk), .d(shared[3:0]), .q(q_shared));
  take t_slow (.clk(clk), .d(slow[3:0]), .q(q_slow));
  take t_cell (.clk(clk), .d(cells[1]), .q(q_cell));
  take t_cat (.clk(clk), .d({hi, lo}), .q(q_cat));
  take t_forced (.clk(clk), .d(forced[3:0]), .q(q_forced));
  take t_viewed (.clk(clk), .d(viewed[5:2]), .q(q_viewed));

  always #5 clk = ~clk;

  // Inputs change between edges, every few cycles, one writer kind at a time.
  initial begin
    a = 4'h1; b = 4'h2; s = 4'h3; v0 = 4'h4; v1 = 4'h5;
    en0 = 1'b1; en1 = 1'b0; ga = 1'b0; gb = 1'b1;
    #102 a = 4'h7;
    #100 b = 4'hc;
    #100 begin ga = 1'b1; s = 4'h9; end
    #100 begin en0 = 1'b0; en1 = 1'b1; end
    #100 force forced[3:0] = 4'h9;
    #100 force t_viewed.d = 4'h6;
    #100 begin release forced[3:0]; v1 = 4'ha; end
    #100 release t_viewed.d;
    #100 begin a = 4'h0; b = 4'h0; end
  end

  logic [33:0] last;
  always @(negedge clk) begin
    if ({q_bus, q_port, q_gate, q_shared, q_slow, q_cell, q_cat, q_forced, q_viewed} !== last)
      $display("%0t bus=%h port=%h gate=%b shared=%h slow=%h cell=%h cat=%h forced=%h viewed=%h",
               $time, q_bus, q_port, q_gate, q_shared, q_slow, q_cell, q_cat, q_forced,
               q_viewed);
    last <= {q_bus, q_port, q_gate, q_shared, q_slow, q_cell, q_cat, q_forced, q_viewed};
  end

  initial begin
    #1000 $finish;
  end
endmodule
