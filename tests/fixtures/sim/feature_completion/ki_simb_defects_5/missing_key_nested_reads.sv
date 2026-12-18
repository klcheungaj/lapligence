// Element reads through a nonexistent key of an associative array of
// queues read the array's default: without a `default:` key, the default of
// the element type, with the warning of a read of a nonexistent entry, as a
// read of the entry itself gives (IEEE 1800-2009 7.8.6, 7.9.11).
`timescale 1ns / 1ns
module tb;
  logic [7:0] lq[int][$];
  int iq[int][$];
  logic [7:0] sq[string][$];
  int one[int];
  logic [7:0] t[$];
  logic [7:0] b;
  int n;
  initial begin
    lq[1] = '{8'h5a, 8'h6b};
    iq[1] = '{4};
    sq["a"] = '{8'h3c};
    one[1] = 2;

    b = 8'h11;
    b = lq[9][0];
    $display("logic element: [%b]", b);
    b = lq[1][1];
    $display("present logic element: [%h]", b);
    n = 5;
    n = iq[9][0];
    $display("int element: [%0d]", n);
    b = 8'h11;
    b = sq["z"][0];
    $display("string key element: [%b]", b);
    t = lq[9];
    $display("whole entry size: %0d", t.size());
    n = 5;
    n = one[6];
    $display("one level: [%0d]", n);
    $display("entries: %0d %0d %0d %0d", lq.num(), iq.num(), sq.num(), one.num());
    $finish;
  end
endmodule
