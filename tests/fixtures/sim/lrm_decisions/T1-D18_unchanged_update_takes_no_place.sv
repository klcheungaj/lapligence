// Decision T1-D18: a nonblocking update that leaves its target as it is is
// no update event and takes no place among the updates of its batch. When
// one process updates a variable or an array element more than once in one
// time step, the target is first written, and the processes sensitive to it
// are woken, where the first update that changes it is performed: after the
// updates of other targets executed between an unchanged earlier update and
// the changing one. Here combinational procedures of one level of the logic
// (decision T1-D15) write r1 and r2, so each keeps the value of the reader
// evaluated last, the reader of the target written last; the readers of each
// pair are declared in both orders. The enable of the later updates is set
// at run time.
//
// IEEE 1800-2009 4.3 (SystemVerilog-1800-2009.txt L3039-3040): "Every change
// in state of a net or variable in the system description being simulated
// is considered an update event." 4.9.4 L3536-3537: "A nonblocking
// assignment statement (see 10.4.2) always computes the updated value and
// schedules the update as an NBA update event". 4.6 L3443-3444:
// "Nonblocking assignment updates shall be performed in the order the
// statements were executed (see 10.4.2)." 4.7 L3465-3466: "One source of
// nondeterminism is the fact that active events can be taken off the Active
// or Reactive event region and processed in any order."
//
// The final values hold for every conforming simulator; which reader runs
// last is not determined, so those lines carry the `llg` label. Steps: 10 a
// whole variable, 20 a part select, 30 an array cell with another cell of
// the array updated between, 40 a variable updated in two turns of its
// procedure in one time step, 50 a change undone by a later update (no
// update event, decision T1-D11).
`timescale 1ns / 1ns
module tb;
  logic [4:0] ck = 5'd0;
  logic en = 1'b0, s = 1'b0;
  logic a = 1'b0, b = 1'b0, d = 1'b0, p = 1'b0, q = 1'b0, c = 1'b0, e = 1'b0;
  logic [7:0] v = 8'h00;
  logic [3:0] n [0:3] = '{default: 4'd0};
  logic [7:0] r1, r2;

  always @* r1 = {7'h10, a};
  always @* r1 = {7'h20, b};
  always @* r2 = {7'h20, b};
  always @* r2 = {7'h10, a};
  always @* r1 = {4'h3, v[7:4]};
  always @* r1 = {7'h40, d};
  always @* r2 = {7'h40, d};
  always @* r2 = {4'h3, v[7:4]};
  always @* r1 = {4'h5, n[1]};
  always @* r1 = {4'h6, n[2]};
  always @* r2 = {4'h6, n[2]};
  always @* r2 = {4'h5, n[1]};
  always @* r1 = {7'h70, p};
  always @* r1 = {7'h00, q};
  always @* r2 = {7'h00, q};
  always @* r2 = {7'h70, p};
  always @* r1 = {7'h48, c};
  always @* r1 = {7'h4c, e};
  always @* r2 = {7'h4c, e};
  always @* r2 = {7'h48, c};

  always @(posedge ck[0]) begin a <= a; b <= ~b; if (en) a <= ~a; end
  always @(posedge ck[1]) begin v[3:0] <= v[3:0]; d <= ~d; if (en) v[7:4] <= 4'h9; end
  always @(posedge ck[2]) begin n[1] <= n[1]; n[2] <= n[2] + 4'd1; if (en) n[1] <= 4'd3; end
  always @(posedge ck[3] or posedge s) begin p <= p ^ s; if (!s) q <= ~q; end
  always @(posedge ck[4]) begin c <= ~c; e <= ~e; if (en) c <= c; end

  initial begin
    #5 en = 1'b1;
    #5 ck[0] = 1'b1;
    #1 $display("%0t a=%b b=%b", $time, a, b);
    $display("%0t llg r1=%h r2=%h", $time, r1, r2);
    #9 ck[1] = 1'b1;
    #1 $display("%0t v=%h d=%b", $time, v, d);
    $display("%0t llg r1=%h r2=%h", $time, r1, r2);
    #9 ck[2] = 1'b1;
    #1 $display("%0t n1=%0d n2=%0d", $time, n[1], n[2]);
    $display("%0t llg r1=%h r2=%h", $time, r1, r2);
    #9 ck[3] = 1'b1;
    #0 s = 1'b1;
    #1 $display("%0t p=%b q=%b", $time, p, q);
    $display("%0t llg r1=%h r2=%h", $time, r1, r2);
    #9 ck[4] = 1'b1;
    #1 $display("%0t c=%b e=%b", $time, c, e);
    $display("%0t llg r1=%h r2=%h", $time, r1, r2);
    $finish;
  end
endmodule
