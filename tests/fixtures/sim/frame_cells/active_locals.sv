// llg-test-fixture: tests/fixtures/sim/frame_cells/active_locals.sv
// Blocking stores to the locals of bodies that run only in the Active region:
// a clock domain member, a combinational member and the functions only they
// call. Other functions members call are also called from the initial
// process, a $strobe argument or a task, and one is called from nowhere.
`timescale 1ns / 1ns
module tb;
    logic clk = 1'b0;
    logic [7:0] din = 8'h00;
    logic [7:0] sr [0:7] = '{default: 8'h00};
    logic [3:0] lead;
    logic [15:0] sum;
    logic [7:0] bump = 8'h00;
    logic [7:0] twice;

    // Only the combinational member calls it.
    function automatic logic [3:0] lzc8(input logic [7:0] v);
        logic [3:0] n;
        n = 4'd8;
        for (int i = 0; i < 8; i++) begin
            if (v[i]) begin
                n = 4'(7 - i);
            end
        end
        return n;
    endfunction

    // The clock domain member and the initial process call it.
    function automatic logic [7:0] rev8(input logic [7:0] v);
        logic [7:0] r;
        for (int i = 0; i < 8; i++) begin
            r[i] = v[7 - i];
        end
        return r;
    endfunction

    // A clock domain member and a $strobe argument call it.
    function automatic logic [7:0] inc8(input logic [7:0] v);
        logic [7:0] t;
        t = v + 8'd1;
        return t;
    endfunction

    // A combinational member and a task call it.
    function automatic logic [7:0] dbl8(input logic [7:0] v);
        logic [7:0] t;
        t = {v[6:0], 1'b0};
        return t;
    endfunction

    task automatic show(input logic [7:0] v);
        $display("show %h", dbl8(v));
    endtask

    // Nothing calls it.
    function automatic int unused_sum(input int n);
        int c;
        c = 0;
        for (int i = 0; i < n; i++) begin
            c = c + i;
        end
        return c;
    endfunction

    always @(posedge clk) begin
        for (int i = 7; i > 0; i--) begin
            sr[i] <= sr[i - 1];
        end
        sr[0] <= rev8(din);
    end

    always @(posedge clk) begin
        bump <= inc8(din);
    end

    always_comb begin
        twice = dbl8(sr[1]);
    end

    always_comb begin
        automatic logic [15:0] acc = 16'd0;
        for (int j = 0; j < 8; j++) begin
            acc = acc + {8'd0, sr[j]};
        end
        sum = acc;
        lead = lzc8(sr[7]);
    end

    initial begin
        $display("rev %h %h", rev8(8'h01), rev8(8'hc4));
        show(8'h21);
        for (int c = 0; c < 10; c++) begin
            din = 8'(c * 37 + 1);
            #1 clk = 1'b1;
            #1 clk = 1'b0;
            $display("c%0d sr7=%h sum=%h lead=%0d bump=%h twice=%h", c, sr[7], sum, lead, bump,
                     twice);
        end
        $strobe("strobe %h", inc8(bump));
        #1 $finish(0);
    end
endmodule
