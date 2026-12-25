// `%p` of fixed arrays of queues, dynamic and associative arrays: each
// non-empty inner row ends with a space, the outermost brace of the printed
// array does not, and the array as a record member or a queue element does.
`timescale 1ns/1ns
typedef struct { int q[2][$]; int n; } fq_t;
typedef struct { fq_t r; int n; } rfq_t;
module tb;
  int q[2][$];
  int q3[2][2][$];
  int d2[2][];
  int a2[2][string];
  fq_t fq;
  rfq_t rfq;
  fq_t qfq[$];
  initial begin
    q[1].push_back(1);
    $display("1 %p", q);
    q3[1][0].push_back(2);
    $display("2 %p", q3);
    d2[0] = new[2];
    $display("3 %p", d2);
    a2[1]["x"] = 3;
    $display("4 %p", a2);
    fq.q[0].push_back(4);
    $display("5 %p", fq);
    rfq.r.q[1].push_back(5);
    $display("6 %p", rfq);
    qfq.push_back(fq);
    $display("7 %p", qfq);
    $display("8 %p", fq.q);
    $finish;
  end
endmodule
