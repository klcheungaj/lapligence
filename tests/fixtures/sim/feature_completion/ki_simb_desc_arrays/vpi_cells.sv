// A VPI application reads and writes elements of a fixed array of 5000
// strings, which stores its elements on use, and of a 4-element one: the
// array size, elements by index and an iteration over every element.
`timescale 1ns / 1ns
module tb;
    string big [5000];
    string few [4];
    initial begin
        big[10] = "ten";
        big[4999] = "last";
        few[1] = "one";
        $walk();
        $display("after %s|%s|%s|%s|", big[20], big[4999], big[0], few[2]);
        $finish;
    end
endmodule
