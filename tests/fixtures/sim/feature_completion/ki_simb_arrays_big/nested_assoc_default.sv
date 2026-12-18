// A `default:` key in a pattern for an associative array of queues or dynamic
// arrays gives the value a read of a missing key yields: an element, the
// size and the whole value of the missing entry. A method call on a missing
// entry creates it from that value.
`timescale 1ns / 1ns
module tb;
    typedef logic [7:0] bytes_t[$];
    typedef int ints_t[];
    logic [7:0] dq[int][$];
    int sd[string][];
    logic [7:0] t[$];
    int n;
    initial begin
        dq = '{3: bytes_t'{8'h01}, default: bytes_t'{8'h55, 8'h66}};
        $display("num %0d, missing size %0d, elements %h %h", dq.num(), dq[9].size(),
                 dq[9][0], dq[9][1]);
        $display("present size %0d, element %h", dq[3].size(), dq[3][0]);
        t = dq[9];
        $display("whole missing entry: size %0d, %h %h", t.size(), t[0], t[1]);
        n = dq[9].sum() with (int'(item));
        $display("sum %0d, num %0d", n, dq.num());
        dq[4].push_back(8'h77);
        $display("pushed: num %0d, size %0d, %h %h %h", dq.num(), dq[4].size(), dq[4][0],
                 dq[4][1], dq[4][2]);
        sd = '{"a": ints_t'{1, 2}, default: ints_t'{7}};
        $display("num %0d, present %0d, missing %0d size %0d", sd.num(), sd["a"][1],
                 sd["zz"][0], sd["zz"].size());
        $finish;
    end
endmodule
