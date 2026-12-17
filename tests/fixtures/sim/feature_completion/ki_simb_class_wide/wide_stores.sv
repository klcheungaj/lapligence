`timescale 1ns/1ps
// Wide values (65 to 1024 bits) stored whole and by selects: bitwise,
// arithmetic, shifts, concatenations, conversions, comparisons and
// reductions with X and Z entering and leaving.
module lane #(parameter int W = 65);
  logic [W-1:0] a, b, c, d, r;
  logic [W:0] e;
  logic signed [W-1:0] s, t;
  bit [W-1:0] two;
  logic [W-1:0] q [0:3];
  logic [7:0] k;
  wire [W-1:0] n = a ^ ~b;
  event shift;

  function automatic logic [W-1:0] pattern(input int seed);
    logic [W-1:0] v;
    v = '0;
    for (int j = 0; j < (W + 31) / 32; j++)
      v[j*32 +: 32] = seed * (j + 3) + 32'h9e37_79b9;
    return v;
  endfunction

  // The net `n` settles before the values are shown.
  task automatic show(input string tag);
    #1;
    $display("%0d %s a=%h b=%h", W, tag, a, b);
    $display("%0d %s c=%h d=%h e=%h", W, tag, c, d, e);
    $display("%0d %s s=%h t=%h two=%h r=%h n=%h", W, tag, s, t, two, r, n);
    $display("%0d %s eq=%b ne=%b ceq=%b lt=%b ge=%b slt=%b sge=%b", W, tag,
             a == b, a != c, a === d, a < b, b >= c, s < t, s >= t);
    $display("%0d %s or=%b and=%b xor=%b nor=%b nand=%b xnor=%b not=%b", W, tag,
             |a, &d, ^c, ~|e, ~&b, ~^r, !c);
  endtask

  always @(shift) begin
    q[0] <= a;
    q[1] <= q[0];
    q[2] <= q[1] ^ b;
    q[3] <= {q[2][W/2-1:0], q[2][W-1:W/2]};
  end

  initial begin
    #(W);
    k = 8'd3;
    a = pattern(1);
    b = pattern(2);
    c = a & b; d = a | ~b; e = a + b; r = a - b;
    s = pattern(3); t = -s;
    two = {a[W-2:0], 1'b1} ^ b;
    show("known");
    c = (a ^ b) + (c - d); d = {a[W/2-1:0], b[W-1:W/2]};
    e = {1'b0, a} - {1'b0, b};
    s = s >>> 3; t = t << 5; r = a >> 7; two = b << 1;
    show("shift");
    a[W/2] = 1'bx; b[3] = 1'bz;
    c = a & b; d = a | ~b; e = a + b; r = {a[W-9:0], 8'hz5}; two = a ^ b;
    s = a; t = $signed(b) >>> 2;
    show("xz");
    a[W/2] = 1'b0; b[3] = 1'b1;
    c = a & b; d = a | ~b; e = a + b; r = {a[W-9:0], 8'h05}; two = a ^ b;
    s = a; t = $signed(b) >>> 2;
    show("known again");
    for (int i = 0; i < W / 32; i++) r[i*32 +: 32] = i * 32'h0101_0101;
    c = pattern(7);
    c[W-40 +: 40] = 40'hxx_1234_zz56;
    show("selects");
    c[W-40 +: 40] = 40'h00_1234_0056;
    d[W-3 +: 8] = 8'hff;
    r[k*16 +: 16] = 16'hcafe;
    e[W -: 9] = 9'h1ab;
    show("selects known");
    c = k[0] ? a : b; two = k[1] ? {a[W-33:0], 32'hdead_beef} : ~b;
    d = (a == b) ? c : {(W+31)/32{32'hface_b00c}};
    show("mux");
    -> shift; #1 $display("%0d q %h %h %h %h", W, q[0], q[1], q[2], q[3]);
    -> shift; #1 $display("%0d q %h %h %h %h", W, q[0], q[1], q[2], q[3]);
    a = 'x;
    -> shift; #1 $display("%0d q %h %h %h %h", W, q[0], q[1], q[2], q[3]);
    c = a & b; e = a + b; s = a;
    show("all x");
  end
endmodule

module tb;
  lane #(65) l65();
  lane #(128) l128();
  lane #(129) l129();
  lane #(512) l512();
  lane #(1024) l1024();
  initial #2000 $finish;
endmodule
