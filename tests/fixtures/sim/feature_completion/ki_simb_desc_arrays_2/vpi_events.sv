// A VPI application reaches an event array of 5000 elements, which keeps
// them on use also in a model that keeps the VPI catalog: the array is a
// vpiNamedEventArray of vpiNamedEvent elements (decision A19-D69), and
// vpi_put_value on an element triggers it.
`timescale 1ns / 1ns
module tb;
    event ev [5000];
    initial begin
        fork
            begin
                @(ev[4999]);
                $display("woke on ev[4999] at %0t", $time);
            end
            begin
                #1 $events;
            end
        join
        $finish;
    end
endmodule
