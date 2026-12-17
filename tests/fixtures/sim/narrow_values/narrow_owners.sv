// Narrow owners: locals initialized from literals, two-state locals fed
// unknown values, whole element reads at constant, out-of-range, unknown and
// run-time indices, and element-to-element assignments, in static and
// automatic code.
module tb;
  logic [15:0] mem [0:7];
  bit [15:0] mem2 [0:7];
  logic [7:0] down [3:0];
  logic [11:0] big [0:4999];
  integer idx;
  logic [3:0] xi;
  int count;

  task automatic inits(input logic [7:0] a);
    logic [15:0] m = 8'shF0;
    logic [15:0] u = 8'hF0;
    bit [3:0] b = '1;
    logic [5:0] x;
    int k = -1;
    byte c = 8'h80;
    bit [7:0] t = 8'b1x0z_0101;
    logic [3:0] z4 = 'z;
    logic signed [9:0] n = -3;
    logic [63:0] w = 64'hFEDC_BA98_7654_3210;
    logic one = 1'b1;
    logic [32:0] wide33 = 33'h1_8000_0001;
    $display("inits %h %h %b %b %0d %0d %b %b %0d %h %b %h a=%h", m, u, b, x, k, c, t, z4, n, w,
             one, wide33, a);
    m = m + 1;
    k = k + a;
    x = x + 1;
    t = t + a;
    z4 = a[3:0];
    $display("after %h %0d %b %b %b", m, k, x, t, z4);
  endtask

  task static_counter;
    static logic [7:0] s1 = 8'h5A;
    static int calls = 0;
    calls++;
    s1 = s1 + 8'h11;
    $display("static %0d %h", calls, s1);
  endtask

  task automatic two_state(input logic [7:0] v);
    int i = 0;
    bit [7:0] b;
    shortint s;
    bit [63:0] d = 64'hFFFF_FFFF_FFFF_FFFF;
    b = v;
    i = v;
    s = i - 300;
    for (int j = 0; j < 3; j++) begin
      i = i + j;
      b = b + 1;
    end
    b[3] = 1'bx;
    b[7:6] = 2'bz1;
    i++;
    d = d + i;
    $display("2s %0d %b %0d %h", i, b, s, d);
  endtask

  function automatic int local_array(input int k);
    int arr [0:3] = '{1, 2, 3, 4};
    logic [7:0] lx [0:2];
    arr[k] = arr[k] + arr[0];
    lx[1] = 8'h3c;
    return arr[k] + arr[1] + arr[k + 4] + int'(lx[1]) + int'(lx[k]);
  endfunction

  initial begin
    inits(8'h05);
    inits(8'bx);
    static_counter();
    static_counter();
    two_state(8'bx1z0_0101);
    two_state(8'h7f);
    for (int i = 0; i < 2; i++) begin
      automatic int acc = 5 + i;
      automatic logic [4:0] lx;
      acc = acc * 2;
      lx = lx + acc;
      $display("loop %0d %0d %b", i, acc, lx);
    end

    for (int i = 0; i < 8; i++) mem[i] = 16'h1000 + i * 3;
    for (int i = 0; i < 8; i++) mem2[i] = 16'h1000 + i * 3;
    mem[5] = 16'bx0z1_0000_1111_xxxx;
    $display("c %h %h %b", mem[0], mem[7], mem[5]);
    $display("oor %h %h %h", mem[8], mem[-1], mem2[9]);
    idx = 3;
    $display("r3 %h", mem[idx]);
    idx = 9;
    $display("r9 %h %h", mem[idx], mem2[idx]);
    idx = 'x;
    $display("rx %h %h", mem[idx], mem2[idx]);
    xi = 4'b01x1;
    $display("rxi %h", mem[xi]);
    mem[1] = mem[2];
    mem[3] = mem[3];
    idx = 4;
    mem[idx] = mem[idx] + 1;
    mem[idx + 2] = mem[idx + 1];
    mem[7] = mem[idx - 10];
    mem2[2] = mem[5];
    mem2[3] = mem[idx - 10];
    idx = 'x;
    mem[idx] = 16'hdead;
    mem2[idx] = mem[0];
    $display("m %h %h %h %b %b %h", mem[1], mem[3], mem[4], mem[6], mem[7], mem[0]);
    $display("m2 %h %h", mem2[2], mem2[3]);
    count = 0;
    for (int i = 0; i < 8; i++) if (mem[i] == mem2[i]) count++;
    $display("eq %0d", count);
    $display("nested %h %h", mem[mem2[0][2:0]], mem[mem[0][3:0]]);

    for (int i = 0; i < 4; i++) down[i] = 8'h20 + i;
    down[1] = down[3];
    $display("down %h %h %h %h", down[3], down[2], down[1], down[0]);

    big[4999] = 12'habc;
    big[17] = big[4999];
    big[18] = big[5000];
    idx = 4999;
    big[idx - 1] = big[idx] + big[17];
    $display("big %h %h %h %h %h", big[17], big[18], big[4998], big[idx], big[0]);

    $display("arr %0d %0d", local_array(1), local_array(3));
  end
endmodule
