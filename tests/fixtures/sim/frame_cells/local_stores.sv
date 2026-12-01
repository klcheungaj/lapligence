// llg-test-fixture: tests/fixtures/sim/frame_cells/local_stores.sv
// Blocking writes to locals in frame cells: whole, selected, truncating,
// sign-extending and X-dependent stores in functions, a local kept across
// delays in a task, and a local that another fork branch waits on.
`timescale 1ns / 1ns
module tb;
    // The highest set bit wins, as in an RTL leading-zero counter.
    function automatic logic [4:0] lzc8(input logic [7:0] v);
        logic [4:0] n;
        n = 5'd8;
        for (int i = 0; i < 8; i++) begin
            if (v[i]) begin
                n = 5'(unsigned'(7 - i));
            end
        end
        return n;
    endfunction

    function automatic logic [15:0] mix(input logic [7:0] a, input logic signed [3:0] s);
        logic [15:0] acc;
        logic signed [7:0] wide;
        logic [3:0] nib;
        acc = 16'h0000;
        acc[7:0] = a;
        acc[11:8] = a[3:0];
        wide = s;
        nib = a;
        acc[15:12] = nib ^ wide[7:4];
        return acc;
    endfunction

    task automatic count_up(input int unsigned steps, output int unsigned result);
        int unsigned sum;
        sum = 0;
        for (int unsigned k = 1; k <= steps; k++) begin
            #1 sum = sum + k;
        end
        result = sum;
    endtask

    int unsigned total;
    initial begin
        automatic logic [7:0] watched = 8'd0;
        $display("lzc %0d %0d %0d %0d %0d", lzc8(8'h00), lzc8(8'h01), lzc8(8'h80), lzc8(8'h14),
                 lzc8(8'b0000_x000));
        $display("mix %h %h", mix(8'hA7, -4'sd6), mix(8'h3C, 4'sd5));
        count_up(4, total);
        $display("sum %0d at %0t", total, $time);
        fork
            begin
                @(watched);
                $display("woke %0d at %0t", watched, $time);
            end
            #3 watched = 8'd9;
        join
        $finish(0);
    end
endmodule
