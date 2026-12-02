`timescale 1ns / 1ps
// Decision SB-D4: the updates of drivers that mature at the same time all
// take effect before their net is resolved again, so two tri-state drivers
// with equal turn-off delays, released together, take a pulled-up net from
// their conflict straight to the pull-up value: no edge to the value of
// either driver, whichever is declared first. IEEE 1800-2009 4.7 L3465-3466:
// "active events can be taken off the Active or Reactive event region and
// processed in any order"; 28.16 L48381: "The third delay refers to the
// transition to the high-impedance value."
module tb;
    logic oe = 1'b0;
    tri pad, pad2;
    pullup (pull1) pu (pad);
    pullup (pull1) pu2 (pad2);
    bufif1 #(0.5, 0.6, 0.3) one (pad, 1'b1, oe);
    bufif1 #(0.5, 0.6, 0.3) zero (pad, 1'b0, oe);
    bufif1 #(0.5, 0.6, 0.3) zero2 (pad2, 1'b0, oe);
    bufif1 #(0.5, 0.6, 0.3) one2 (pad2, 1'b1, oe);
    int neg = 0, neg2 = 0;
    always @(negedge pad) neg++;
    always @(negedge pad2) neg2++;
    initial begin
        #10 oe = 1'b1;
        #10 $display("on: pad=%b neg=%0d pad2=%b neg2=%0d", pad, neg, pad2, neg2);
        oe = 1'b0;
        #10 $display("off: pad=%b neg=%0d pad2=%b neg2=%0d", pad, neg, pad2, neg2);
        $finish;
    end
endmodule
