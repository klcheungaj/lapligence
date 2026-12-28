// llg-test-fixture: tests/fixtures/sim/frame_cells/block_entry.sv
// Block automatics take their declared initial value at every entry to their
// block, also where other statements of the same process, task or function
// are not proven (the queue methods): in loops with and without delays, in a
// task two processes run at once and in a recursive function whose block
// locals live across the recursive call.
`timescale 1ns / 1ns
module tb;
    int q[$];
    int base = 4;
    int lanes[4];
    logic clk = 1'b0;
    always #5 clk = ~clk;

    function automatic int nest(input int n);
        int total = 0;
        if (q.size() > 100) total = -1;
        for (int k = 0; k < 2; k++) begin
            automatic logic [99:0] w = {68'h0, n * 10 + k};
            automatic int v = n;
            if (n > 0 && k == 0) total += nest(n - 1);
            total += int'(w[31:0]) + v;
        end
        return total;
    endfunction

    task automatic worker(input int id, input int delay);
        q.push_back(id);
        for (int r = 0; r < 2; r++) begin
            automatic logic [7:0] tag;
            automatic logic [127:0] acc = {96'h0, id};
            $display("%0t worker %0d r=%0d in tag=%h acc=%0d", $time, id, r, tag, acc);
            tag = 8'(unsigned'(id * 16 + r));
            #(delay);
            acc = acc + 128'(tag);
            $display("%0t worker %0d r=%0d out tag=%h acc=%0d", $time, id, r, tag, acc);
        end
    endtask

    initial begin
        q.push_back(base);
        for (int r = 0; r < 3; r++) begin
            automatic logic [7:0] n;
            automatic logic [99:0] w;
            automatic int c;
            automatic int d = r * 10 + base;
            automatic real x;
            automatic bit [69:0] b;
            automatic logic signed [64:0] s = -r;
            $display("in  r=%0d n=%h w=%h c=%0d d=%0d x=%0.1f b=%h s=%0d", r, n, w, c, d, x, b, s);
            if (c < 0) $error("negative %0d", c);
            n = 8'(unsigned'(r + 1));
            w = {4'(r), 96'h1};
            c = c + 5;
            d++;
            x = x + 1.5;
            b = ~b;
            s = s - 1;
            $display("out r=%0d n=%h w=%h c=%0d d=%0d x=%0.1f b=%h s=%0d %s", r, n, w, c, d, x,
                     b, s, $sformatf("<%0d>", c));
        end
        $display("nest %0d", nest(3));
        fork
            worker(1, 3);
            begin
                #1;
                worker(2, 4);
            end
        join
        #40;
        $display("%0t q=%0d", $time, q.size());
        $finish;
    end

    // A driver that re-enters two loops at every falling clock edge.
    initial begin
        automatic int rounds = 0;
        while (1) begin
            @(negedge clk);
            for (int k = 0; k < 4; k++) begin
                automatic int seen;
                if (seen != 0) $error("lane %0d kept %0d", k, seen);
                seen = lanes[k] + k + 1;
                lanes[k] = seen;
            end
            for (int k = 3; k >= 0; k--) begin
                automatic logic [65:0] wide;
                if (wide !== 66'bx) $error("wide kept %h", wide);
                wide = {lanes[k], 34'h0};
            end
            rounds++;
            if (rounds == 3) break;
        end
        $display("%0t lanes %0d %0d %0d %0d q=%0d", $time, lanes[0], lanes[1], lanes[2], lanes[3],
                 q.size());
    end
endmodule
