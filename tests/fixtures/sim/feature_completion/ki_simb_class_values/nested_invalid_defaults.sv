// An element read through an invalid index of a queue, dynamic array or
// associative array of containers is the default of the element type: its
// value, width and sign (IEEE 1800-2009 7.4.6, 7.8.6).
module tb;
  int qq[$][$];
  logic [7:0] lq[$][$];
  int dq[][$];
  logic [7:0] ldq[][$];
  int aq[int][$];
  logic [7:0] laq[int][$];
  int t[$];
  logic [7:0] lt[$];
  int n;
  logic [7:0] b;
  initial begin
    t = '{3};
    lt = '{8'h5a};
    qq.push_back(t);
    lq.push_back(lt);
    dq = new[1];
    dq[0] = t;
    ldq = new[1];
    ldq[0] = lt;
    aq[1] = t;
    laq[1] = lt;

    n = 5;
    n = qq[7][0];
    $display("queue int: [%d]", n);
    n = n - 1;
    $display("queue int minus one: [%d]", n);
    b = 8'h11;
    b = lq[7][0];
    $display("queue logic: [%b]", b);
    b = b + 8'd1;
    $display("queue logic plus one: [%b]", b);

    n = 5;
    n = dq[4][0];
    $display("dynamic int: [%d]", n);
    n = n - 1;
    $display("dynamic int minus one: [%d]", n);
    b = 8'h11;
    b = ldq[4][0];
    $display("dynamic logic: [%b]", b);

    n = 5;
    n = aq[2][0];
    $display("associative int: [%d]", n);
    n = n - 1;
    $display("associative int minus one: [%d]", n);
    b = 8'h11;
    b = laq[2][0];
    $display("associative logic: [%b]", b);

    $display("valid elements: %0d %0d %0d %h %h %h", qq[0][0], dq[0][0], aq[1][0],
             lq[0][0], ldq[0][0], laq[1][0]);
    $finish;
  end
endmodule
