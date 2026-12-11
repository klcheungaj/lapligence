// Memories at 32,768 cells and one cell above, copied whole, compared,
// updated by a nonblocking whole copy, and a cell read by $past.
`timescale 1ns / 1ns
module tb;
    logic [15:0] at_bound [0:32767];
    bit [15:0] above [0:32768];
    bit [15:0] copy [0:32768];
    bit [15:0] later [0:32768];
    bit [7:0] hist [0:40000];
    bit clk;
    int idx = 35000;
    event go;

    always #5 clk = ~clk;
    always @(go) later <= copy;
    always @(posedge clk) $display("%0t past %0d now %0d", $time, $past(hist[idx]), hist[idx]);

    initial begin
        at_bound[0] = 1;
        at_bound[32767] = 2;
        above[0] = 5;
        above[32767] = 3;
        above[32768] = 4;
        copy = above;
        $display("at %h %h %h", at_bound[0], at_bound[32767], at_bound[100]);
        $display("above %h %h %h %h", above[0], above[32767], above[32768], above[16384]);
        $display("copy %h %h %h eq %b", copy[0], copy[32767], copy[32768], copy == above);
        copy[32768] = 9;
        $display("changed eq %b", copy == above);
        #1 -> go;
        $display("later before %h", later[32768]);
        #1 $display("later after %h %h", later[32768], later[32767]);
        repeat (3) @(negedge clk) hist[idx] = hist[idx] + 1;
        @(negedge clk) $finish;
    end
endmodule
