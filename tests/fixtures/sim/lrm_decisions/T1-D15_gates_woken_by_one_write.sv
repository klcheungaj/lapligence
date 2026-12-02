// Decision T1-D15: combinational logic settles before other processes run;
// pending combinational processes with no dependency between them are
// evaluated in the order they were woken: the order of the writes for
// separate writes, and for the processes one write wakes the order of their
// declarations. Here the processes are gates, two per net: the nets w and v
// have a strong and a weak three-state driver each, u one buffer. A write of
// `d` wakes all five gates, a write of `en1` or `en2` one gate of w and one
// of v. The nets change in the order of the gates' declarations (u, w, v),
// and so do the waiters on them run, at every step and whichever enable is
// written first.
//
// IEEE 1800-2009 4.5 (SystemVerilog-1800-2009.txt L3405-3407):
//   "while (region is nonempty) { E = any event from region; remove E from
//   the region;"
// IEEE 1800-2009 4.7 (L3465-3466):
//   "One source of nondeterminism is the fact that active events can be taken
//   off the Active or Reactive event region and processed in any order."
// IEEE 1800-2009 28.6 (L47218, L47226): "These four logic gates model
//   three-state drivers. In addition to logic values 1 and 0, these gates can
//   output z." and "If there is no delay specification, there shall be no
//   propagation delay through the gate."; Table 28-5 (L47257-47258): a bufif1
//   with control 1 outputs its data, with control 0 z.
//
// The text leaves the order open; llg chooses the order above (before, the
// gates one write woke changed places at every wake, and the waiters with
// them). The waiters are declared against the order of the gates.
`timescale 1ns/1ns
module tb;
  reg en1 = 1'b1, en2 = 1'b1, d = 1'b1;
  wire u, w, v;
  buf u1 (u, d);
  bufif1 (strong0, strong1) w1 (w, d, en1);
  bufif1 (weak0, weak1) w2 (w, d, en2);
  bufif1 (strong0, strong1) v1 (v, d, en1);
  bufif1 (weak0, weak1) v2 (v, d, en2);
  always @(v) if ($time > 0) $display("%0t v=%b", $time, v);
  always @(w) if ($time > 0) $display("%0t w=%b", $time, w);
  always @(u) if ($time > 0) $display("%0t u=%b", $time, u);
  initial begin
    #5 d = 1'b0;
    #1 d = 1'b1;
    #1 d = 1'b0;
    #1 d = 1'b1;
    #1 en1 = 1'b0;
    en2 = 1'b0;
    #1 en1 = 1'b1;
    en2 = 1'b1;
    #1 en2 = 1'b0;
    en1 = 1'b0;
    #1 en2 = 1'b1;
    en1 = 1'b1;
    #1 $finish;
  end
endmodule
