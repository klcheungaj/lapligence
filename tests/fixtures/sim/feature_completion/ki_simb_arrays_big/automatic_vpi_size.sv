// An automatic array of 2^31 - 1 elements, the most a VPI frame lists.
`timescale 1ns / 1ns
module tb;
    task automatic fill(input int i);
        bit a [0:2147483646];
        a[2147483646] = 1'b1;
        a[i] = 1'b1;
        $display("cells %b %b %b", a[2147483646], a[i], a[0]);
    endtask
    initial begin
        fill(9);
        $finish;
    end
endmodule
