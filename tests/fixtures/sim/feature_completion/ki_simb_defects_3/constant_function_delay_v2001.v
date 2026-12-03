`timescale 1ns / 1ns
// A continuous assignment and gate delay of a constant function call (IEEE
// 1364-2001 10.3.5) is a constant expression, as 7.14.1 requires there. See
// readme.md.
module tb;
    parameter P = 2;
    function integer double;
        input integer v;
        double = 2 * v;
    endfunction
    reg x;
    wire y, z;
    assign #(double(P)) y = x;
    buf #(double(P) + 1) b(z, x);
    initial begin
        x = 1'b0;
        #10 x = 1'b1;
        #3 $display("%0t y=%b z=%b", $time, y, z);
        #1 $display("%0t y=%b z=%b", $time, y, z);
        #1 $display("%0t y=%b z=%b", $time, y, z);
        $finish;
    end
endmodule
