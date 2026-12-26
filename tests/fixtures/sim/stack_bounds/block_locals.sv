// llg-test-fixture: tests/fixtures/sim/stack_bounds/block_locals.sv
// Generated C stack frames and coroutine frames must not grow with the number
// of blocks that declare locals in a coroutine (IEEE 1800-2009 6.21, 12.7.1):
// a local of at most 64 bits whose block has no suspension is a pooled C
// local, and one whose block has a suspension a pooled frame field
// (`owned/pooled.rs`). Each line between the site markers is one site; the
// frame test repeats them cyclically into tasks of 10 and 100 sites. The task
// suspends before its sites, and the block after them suspends inside. The X
// input runs the exact paths.
`timescale 1ns / 1ns
module tb;
    task automatic task_10(input logic [31:0] x, output logic [31:0] o);
        logic [31:0] a;
        a = x;
        #1;
        // sites begin
        begin automatic logic [31:0] t = a; for (int k = 0; k < 3; k++) t = t + k; a = a ^ (t << 1); end
        begin automatic logic [7:0] u = a[7:0]; u = u * 8'd3; a = {a[31:8], u}; end
        begin automatic int n = 0; for (int k = 0; k < 8; k++) if (a[k]) n++; a = a + n; end
        for (int k = 0; k < 4; k++) begin automatic logic [3:0] q = a[k*4 +: 4]; a[k*4 +: 4] = q ^ 4'h5; end
        begin automatic logic signed [15:0] s = a[15:0]; s = s >>> 2; a = a - 32'(s); end
        begin automatic bit [63:0] d = {a, ~a}; d = d ^ (d >> 7); a = d[40:9]; end
        begin automatic logic [31:0] t = a; t = t ^ x; a = (t > a) ? t : a + 1; end
        begin automatic int i = 5; while (i > 0) begin a = a + i; i--; end end
        begin automatic logic [1:0] c = a[1:0]; a = (c == 2'd1) ? a ^ 32'h55 : a - 32'(c); end
        begin automatic logic [31:0] t = a; t = {t[15:0], t[31:16]}; a = t + 32'd7; end
        // sites end
        begin automatic logic [31:0] t = a; #1; a = t + 32'd7; end
        o = a;
    endtask

    logic [31:0] o1, o2;
    initial begin
        task_10(32'd54321, o1);
        $display("task=%h t=%0t", o1, $time);
        task_10(32'h00x0_12z4, o2);
        $display("task_xz=%h t=%0t", o2, $time);
        $finish(0);
    end
endmodule
