// Ordering an array of 2^25 strings would visit every element: the array
// method limit of fixed arrays stops generation.
`timescale 1ns / 1ns
module tb;
    string s [1 << 25];
    initial begin
        s[3] = "x";
        s.sort();
        $display("%s", s[0]);
    end
endmodule
