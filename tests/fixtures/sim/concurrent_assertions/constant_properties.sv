// llg-test-fixture: tests/fixtures/sim/concurrent_assertions/constant_properties.sv
// IEEE 1800-2009 16.15.1, 16.15.5: concurrent assertions whose property is a
// constant. An assert or assume of a constant that holds, with no pass
// action, shows nothing; every other form keeps each result: a pass action,
// a cover, a constant that fails, an X constant, a known 1 bit beside an X
// bit, a disabled attempt, a gated clock and assertion control tasks.
module chk #(parameter int DEPTH = 4, parameter int LAT = 1) (input logic clk);
    int fails = 0;
    int assume_fails = 0;

    a_params: assert property (@(posedge clk) DEPTH >= 2 && (LAT == 1 || LAT == 2))
        else fails++;
    m_params: assume property (@(posedge clk) DEPTH >= 2)
        else assume_fails++;
endmodule

module tb;
    logic clk = 1'b0;
    logic rst = 1'b1;
    int passes = 0;
    int covers = 0;
    int gated = 0;
    int x_fails = 0;
    int half_fails = 0;
    int dis_fails = 0;

    always #5 clk = ~clk;

    chk #(.DEPTH(4)) good (.clk);
    chk #(.DEPTH(1)) bad (.clk);
    chk #(.LAT(3)) late (.clk);

    a_pass: assert property (@(posedge clk) 1) passes++;
    a_x: assert property (@(posedge clk) 1'bx) else x_fails++;
    a_half: assert property (@(posedge clk) 2'b1x) else half_fails++;
    a_dis: assert property (@(posedge clk) disable iff (rst) 1'b0) else dis_fails++;
    c_true: cover property (@(posedge clk) 1) covers++;
    a_gated: assert property (@(posedge clk iff !rst) 1) gated++;

    initial begin
        #12 rst = 1'b0;
        #20 $assertoff(0, bad);
        #20 $asserton(0, bad);
        #10;
        $display("good %0d %0d bad %0d %0d late %0d %0d", good.fails, good.assume_fails,
                 bad.fails, bad.assume_fails, late.fails, late.assume_fails);
        $display("pass %0d cover %0d gated %0d x %0d half %0d dis %0d", passes, covers, gated,
                 x_fails, half_fails, dis_fails);
        $finish;
    end
endmodule
