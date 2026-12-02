`timescale 1ns / 1ps
// Two tri-state drivers with equal turn-off delays drive opposite values onto
// a pulled-up net. Released in the same time step, both updates mature at the
// same time and the net goes from the conflict straight to the pull-up value:
// no edge to the value of either driver (IEEE 1800-2009 4.7 leaves the order
// of the two update events open). Released 1 ns apart, the net does take the
// value of the driver still on. `pad` has the driver of 1 declared first,
// `pad2` the driver of 0.
module cell_ (
    inout wire pad,
    input logic oe,
    input logic a
);
    bufif1 #(0.5, 0.6, 0.3) drv (pad, a, oe);
endmodule

module tb;
    logic [1:0] oe = 2'b00;
    logic [1:0] a = 2'b01;
    tri pad, pad2;
    pullup (pull1) pu (pad);
    pullup (pull1) pu2 (pad2);
    cell_ p0 (.pad(pad), .oe(oe[0]), .a(a[0]));
    cell_ p1 (.pad(pad), .oe(oe[1]), .a(a[1]));
    cell_ r1 (.pad(pad2), .oe(oe[1]), .a(a[1]));
    cell_ r0 (.pad(pad2), .oe(oe[0]), .a(a[0]));
    int neg = 0, pos = 0, chg = 0, neg2 = 0, pos2 = 0, chg2 = 0;
    always @(negedge pad) neg++;
    always @(posedge pad) pos++;
    always @(pad) chg++;
    always @(negedge pad2) neg2++;
    always @(posedge pad2) pos2++;
    always @(pad2) chg2++;

    task automatic show(input string what);
        #2 $display("%0t %s: pad=%b neg=%0d pos=%0d chg=%0d | pad2=%b neg=%0d pos=%0d chg=%0d",
                    $time, what, pad, neg, pos, chg, pad2, neg2, pos2, chg2);
    endtask

    initial begin
        show("start");
        #8 oe = 2'b11;
        show("on");
        #8 oe = 2'b00;
        show("off by one write");
        #8 oe = 2'b11;
        show("on");
        #8 oe[1] = 1'b0;
        oe[0] = 1'b0;
        show("off by two writes, bit 1 first");
        #8 oe = 2'b11;
        show("on");
        #8 oe[0] = 1'b0;
        oe[1] = 1'b0;
        show("off by two writes, bit 0 first");
        #8 oe = 2'b11;
        show("on");
        #8 oe[0] = 1'b0;
        #1 oe[1] = 1'b0;
        show("off 1 ns apart");
        $finish;
    end
endmodule
