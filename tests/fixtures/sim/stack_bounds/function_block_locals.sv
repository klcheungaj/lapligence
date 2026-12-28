// llg-test-fixture: tests/fixtures/sim/stack_bounds/function_block_locals.sv
// A function's native frame must not grow with the number of blocks that
// declare locals (IEEE 1800-2009 6.21, 13.4.2): a block's automatics live in
// cells pooled across sibling blocks, wide ones with their scope node. The
// queue push keeps the function's own local off frame cells, while the
// blocks' locals are still admitted. Each line between the site markers is
// one site; the frame test repeats them cyclically into functions of 10 and
// 100 sites. The X input runs the exact paths.
`timescale 1ns / 1ns
module tb;
    int trace[$];
    function automatic logic [31:0] func_10(input logic [31:0] x);
        logic [31:0] a;
        a = x;
        trace.push_back(1);
        // sites begin
        begin automatic logic [127:0] w = {a, a, a, a}; w = w + 128'd5; a = a + w[111:80] + 32'(w[7:0]); end
        begin automatic logic [7:0] u = a[7:0]; u = u * 8'd3; a = {a[31:8], u}; end
        begin automatic logic [95:0] w = {a, ~a, a}; w = w ^ (w >> 7); a = w[71:40]; end
        for (int k = 0; k < 4; k++) begin automatic logic [67:0] q = {a, a, a[3:0]}; a = q[35:4] ^ q[67:36] ^ unsigned'(k); end
        begin automatic logic signed [79:0] s = $signed({a, 48'h0}); s = s >>> 9; a = a - s[47:16]; end
        begin automatic bit [63:0] d = {a, ~a}; d = d ^ (d >> 7); a = d[40:9]; end
        begin automatic logic [255:0] t = {8{a}}; t = t * 256'd3; a = (t[31:0] > a) ? t[31:0] : a + 32'd1; end
        begin automatic logic [31:0] i = 5; while (i > 0) begin a = a + i; i--; end end
        begin automatic logic [65:0] c = {a, a, 2'b01}; c = c - 66'd3; a = c[33:2] ^ {c[64:34], 1'b1}; end
        begin automatic logic [31:0] t = a; t = {t[15:0], t[31:16]}; a = t + 32'd7; end
        // sites end
        return a;
    endfunction

    initial begin
        $display("func=%h", func_10(32'd54321));
        $display("func_xz=%h", func_10(32'h00x0_12z4));
        $display("trace=%0d", trace.size());
        $finish(0);
    end
endmodule
