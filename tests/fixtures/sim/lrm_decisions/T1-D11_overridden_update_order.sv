// Decision T1-D11: a nonblocking update that a later update of the same
// target overrides in the same process turn, with only updates, blocking
// stores into other storage, `if`, `case` and plain blocks between, is
// dropped. The target is then first written in the batch at the later
// update, so its waiter wakes after the waiters of the targets updated
// between. An override that may not happen, and a part update before a
// whole update, keep the order of the first update.
//
// IEEE 1800-2009 4.6 (SystemVerilog-1800-2009.txt L3443-3444): "Nonblocking
// assignment updates shall be performed in the order the statements were
// executed (see 10.4.2)." 10.4.2 L13170-13173: "The order of the execution of
// distinct nonblocking assignments to a given variable shall be preserved.
// In other words, if there is clear ordering of the execution of a set of
// nonblocking assignments, then the order of the resulting updates of the
// destination of the nonblocking assignments shall be the same as the
// ordering of the execution (see 4.6)." 4.7 L3465-3466: "One source of
// nondeterminism is the fact that active events can be taken off the Active
// or Reactive event region and processed in any order." The final values
// are those of the last updates either way; the order of the waiters is
// open.
//
// Expected output, by step (each case has its own clock bit):
// - 10: a blocking store into another variable between: b, then a.
// - 20: an `if` and a `case` between, each holding another update: b, a.
// - 30: a delayed update of another variable between: b, then a.
// - 40: the later update inside a begin-end block: b, then a.
// - 50: an element of a two-dimensional array updated twice around another
//   element: m[0][1], then m[1][0].
// - 60: the override may not happen: a, then b.
// - 70: a part update, then a whole update: a, then b.
`timescale 1ns / 1ns
module tb;
  logic [6:0] ck = 7'd0;
  logic en = 1'b0;

  logic [3:0] a1 = 4'd0, b1 = 4'd0, t1;
  always @(posedge ck[0]) begin a1 <= 4'd1; t1 = 4'd3; b1 <= t1; a1 <= 4'd2; end
  always @(a1) if ($time != 0) $display("%0t a1=%0d", $time, a1);
  always @(b1) if ($time != 0) $display("%0t b1=%0d", $time, b1);

  logic [3:0] a2 = 4'd0, b2 = 4'd0, c2 = 4'd0;
  always @(posedge ck[1]) begin
    a2 <= 4'd1;
    if (en) b2 <= 4'd1;
    case (en) 1'b1: c2 <= 4'd1; default: ; endcase
    a2 <= 4'd2;
  end
  always @(a2) if ($time != 0) $display("%0t a2=%0d", $time, a2);
  always @(b2) if ($time != 0) $display("%0t b2=%0d", $time, b2);

  logic [3:0] a3 = 4'd0, b3 = 4'd0, c3 = 4'd0;
  always @(posedge ck[2]) begin a3 <= 4'd1; c3 <= #1 4'd1; b3 <= 4'd1; a3 <= 4'd2; end
  always @(a3) if ($time != 0) $display("%0t a3=%0d", $time, a3);
  always @(b3) if ($time != 0) $display("%0t b3=%0d", $time, b3);

  logic [3:0] a4 = 4'd0, b4 = 4'd0;
  always @(posedge ck[3]) begin a4 <= 4'd1; b4 <= 4'd1; begin a4 <= 4'd2; end end
  always @(a4) if ($time != 0) $display("%0t a4=%0d", $time, a4);
  always @(b4) if ($time != 0) $display("%0t b4=%0d", $time, b4);

  logic [3:0] m5[0:1][0:1] = '{'{4'd0, 4'd0}, '{4'd0, 4'd0}};
  always @(posedge ck[4]) begin m5[1][0] <= 4'd1; m5[0][1] <= 4'd1; m5[1][0] <= 4'd2; end
  always @(m5[1][0]) if ($time != 0) $display("%0t m5[1][0]=%0d", $time, m5[1][0]);
  always @(m5[0][1]) if ($time != 0) $display("%0t m5[0][1]=%0d", $time, m5[0][1]);

  logic [3:0] a6 = 4'd0, b6 = 4'd0;
  always @(posedge ck[5]) begin a6 <= 4'd1; b6 <= 4'd1; if (en) a6 <= 4'd2; end
  always @(a6) if ($time != 0) $display("%0t a6=%0d", $time, a6);
  always @(b6) if ($time != 0) $display("%0t b6=%0d", $time, b6);

  logic [3:0] a7 = 4'd0, b7 = 4'd0;
  always @(posedge ck[6]) begin a7[1:0] <= 2'd1; b7 <= 4'd1; a7 <= 4'd2; end
  always @(a7) if ($time != 0) $display("%0t a7=%0d", $time, a7);
  always @(b7) if ($time != 0) $display("%0t b7=%0d", $time, b7);

  initial begin
    en = 1'b1;
    for (int i = 0; i < 7; i++) begin
      #10 ck[i] = 1'b1;
    end
    #10 $finish;
  end
endmodule
