// llg-test-fixture: tests/fixtures/sim/feature_completion/ki_simb_hybrid/queue_front_pops.sv
// Queues used as FIFOs: front pops interleaved with pushes at both ends,
// inserts and deletes by index, indexing, methods, copies and a bounded
// queue at its bound, after front pops left room before the elements.
`timescale 1ns / 1ns
module tb;
    logic [15:0] fifo [$];
    logic [7:0] bounded [$:3];
    int depth [$];
    logic [15:0] copy [$];
    logic [15:0] word;
    int sum;

    task automatic show(input string tag);
        $write("%s size %0d:", tag, fifo.size());
        foreach (fifo[i]) $write(" %h", fifo[i]);
        $write("\n");
    endtask

    initial begin
        // A stream: two pushes and one pop per step, so the front moves on.
        for (int unsigned step = 0; step < 40; step++) begin
            fifo.push_back(16'(step * 3));
            fifo.push_back(16'(step * 3 + 1));
            word = fifo.pop_front();
            sum += int'(word);
        end
        $display("stream size %0d sum %0d front %h back %h", fifo.size(), sum, fifo[0],
                 fifo[$]);
        // Drain most of it, then reuse the room at both ends.
        while (fifo.size() > 3) void'(fifo.pop_front());
        show("drained");
        fifo.push_front(16'hf000);
        fifo.push_front(16'hf001);
        fifo.push_back(16'hb000);
        show("ends");
        fifo.insert(2, 16'h1234);
        fifo.delete(1);
        fifo[0] = 16'h0aaa;
        show("edits");
        void'(fifo.pop_front());
        fifo.sort();
        show("sorted");
        fifo.reverse();
        copy = fifo;
        void'(fifo.pop_front());
        copy.push_back(16'h7777);
        show("reversed");
        $display("copy size %0d front %h back %h", copy.size(), copy[0], copy[$]);
        fifo.delete();
        fifo.push_back(16'hcafe);
        show("cleared");
        // A bounded queue: front pops, then pushes up to the bound.
        for (int unsigned i = 0; i < 3; i++) bounded.push_back(8'(i + 1));
        void'(bounded.pop_front());
        void'(bounded.pop_front());
        for (int unsigned i = 0; i < 4; i++) bounded.push_back(8'(8'h10 + i));
        $write("bounded size %0d:", bounded.size());
        foreach (bounded[i]) $write(" %h", bounded[i]);
        $write("\n");
        // Popping an empty queue returns the default value.
        for (int i = 0; i < 5; i++) depth.push_back(i);
        while (depth.size() != 0) sum = sum * 2 + depth.pop_front();
        $display("depth %0d sum %0d empty pop %0d", depth.size(), sum, depth.pop_front());
        $finish(0);
    end
endmodule
