// Memories of 2^24 cells with ten cells written: reads of unwritten cells give
// the default, written cells keep their values, and waiters on a cell selected
// by a variable and by a constant see only that cell's changes.
`timescale 1ns / 1ns
module tb;
    logic [31:0] big [0:16777215];
    bit [7:0] bytes [0:16777215];
    logic [31:0] k = 9000000;
    logic [31:0] unknown;

    always @(big[k]) $display("%0t big[k] %h", $time, big[k]);
    always @(big[16777214]) $display("%0t big[16777214] %h", $time, big[16777214]);

    initial begin
        for (logic [31:0] i = 0; i < 9; i++) begin
            big[i * 1677721 + 3] = i + 1;
            bytes[i * 1677721 + 5] = 8'(i + 10);
        end
        big[16777215] = 32'hdeadbeef;
        bytes[16777215] = 8'hff;
        for (logic [31:0] i = 0; i < 9; i++)
            $display("cell %0d %h %h", i, big[i * 1677721 + 3], bytes[i * 1677721 + 5]);
        $display("last %h %h", big[16777215], bytes[16777215]);
        unknown = 0;
        for (logic [31:0] i = 0; i < 100000; i++)
            if (big[i * 167 + 1] === 32'bx && bytes[i * 167 + 1] == 0) unknown++;
        $display("defaults %0d", unknown);
        #1 big[k] = 5;
        #1 big[k + 1] = 6;
        #1 big[k] = 7;
        #1 big[16777214] = 8;
        #1 big[16777213] = 9;
        #1 $finish;
    end
endmodule
