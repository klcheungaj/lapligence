// Arrays above 2^27 cells keep their written cells in a hash table: written
// cells keep their values and unwritten ones read the default, and whole-array
// copies, comparisons, `inside` and reductions take the unwritten cells as
// runs of the default.
`timescale 1ns / 1ns
module tb;
    bit [7:0] h [0:(1 << 27) + 4];
    bit [7:0] c [0:(1 << 27) + 4];
    logic [7:0] x [0:(1 << 27) + 4];
    initial begin
        for (int i = 0; i < 8; i++) h[i * 16777219 + 1] = 8'(i + 1);
        h[(1 << 27) + 4] = 8'hff;
        x[12345678] = 8'h5a;
        for (int i = 0; i < 8; i++)
            $display("h[%0d] = %0d", i * 16777219 + 1, h[i * 16777219 + 1]);
        $display("last %h, unwritten %0d %h, written %h", h[(1 << 27) + 4], h[2], x[0],
                 x[12345678]);
        $display("sum %0d, xor %h, or %h, and %h", h.sum() with (int'(item)), h.xor(), h.or(),
                 h.and());
        $display("plus one %0d", h.sum() with (int'(item) + 1));
        $display("product %0d", h.product() with (longint'((item == 0) ? 8'd1 : item)));
        $display("four-state sum %h, known sum %0d", x.sum(),
                 x.sum() with ((item !== 8'bx) ? int'(item) : 0));
        $display("inside %b %b %b", 8'd3 inside {h}, 8'd200 inside {h}, 8'd0 inside {h});
        c = h;
        $display("copy == %b, != %b", c == h, c != h);
        c[100000000] = 8'd1;
        $display("changed copy == %b, sum %0d", c == h, c.sum() with (int'(item)));
        c = '{default: 8'd2};
        $display("filled sum %0d, cell %0d", c.sum() with (longint'(item)), c[77]);
        $finish;
    end
endmodule
