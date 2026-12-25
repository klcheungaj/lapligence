// Decision A13-D4 (window step): an asynchronous accept_on/reject_on that
// is the consequent of |=> or #=# starts in the time step one design tick
// (here 1ps) after the antecedent's tick. That step exists even when
// nothing else happens then, and the abort condition counts there with its
// sampled value (its value when the tick's step ended) as well as with its
// current value (S38-D13); later steps read current values only.
// - q1: b1 holds until 8: accepted at 5.001, where nothing else happens.
// - q2: b2 rises in the tick's step after the tick and falls at 108:
//   accepted at 105.001 (sampled value).
// - q3: b3 falls in the tick's step after the tick: not seen; q3 fails at
//   its next tick.
// - q4: #=# starts like |=>: accepted at 305.001.
// - q5: reject_on, b5 holds until 408: rejected at 405.001.
// - q6: b6 falls in the step after the tick: seen there (sampled value).
// - q7: b7 rises and falls in one statement of that step: not seen.
// - q8: b8 rises in that step and stays: seen there (current value).
// - q9: nexttime starts at the next clock tick, so b9, which fell at
//   805.001, is not seen.
// - q10, q11: an abort under `and` and under `not` starts with them.
// llg formerly started the window at the first later step with any
// activity and read only current values there (q1, q2, q4, q5, q6, q10 and
// q11 differed).
//
// IEEE 1800-2009 F.3.4.3.3 (SystemVerilog-1800-2009.txt L70633):
// "(S |=> Q) ((S ##1 @(1) 1) |-> Q)." F.5.1.2 (L71037):
// "T p ((accept_on(b) p), c) = (accept_on(b) T p (p, c))." 16.13.14
// (L25265-25267): "The operators accept_on and reject_on are evaluated at
// the granularity of the simulation time step like disable iff but their
// abort condition is evaluated using sampled value as a regular Boolean
// expression in assertions." F.3.4.3.6 (L70653): "(r #=# p)
// (not(r |=> not p))." The text does not say whether a time step with no
// other activity exists; llg follows the industry-standard behaviour.
`timescale 1ns / 1ps
module tb;
  logic c1 = 0, c2 = 0, c3 = 0, c4 = 0, c5 = 0, c6 = 0, c7 = 0, c8 = 0, c9 = 0,
      c10 = 0, c11 = 0;
  logic b1 = 1, b2 = 0, b3 = 1, b4 = 1, b5 = 1, b6 = 1, b7 = 0, b8 = 0, b9 = 1,
      b10 = 1, b11 = 1;
  initial q1: assert property (@(posedge c1) 1'b1 |=> accept_on (b1) 1'b0)
    $display("%0.3f q1 pass", $realtime); else $display("%0.3f q1 fail", $realtime);
  initial q2: assert property (@(posedge c2) 1'b1 |=> accept_on (b2) 1'b0)
    $display("%0.3f q2 pass", $realtime); else $display("%0.3f q2 fail", $realtime);
  initial q3: assert property (@(posedge c3) 1'b1 |=> accept_on (b3) 1'b0)
    $display("%0.3f q3 pass", $realtime); else $display("%0.3f q3 fail", $realtime);
  initial q4: assert property (@(posedge c4) 1'b1 #=# accept_on (b4) 1'b0)
    $display("%0.3f q4 pass", $realtime); else $display("%0.3f q4 fail", $realtime);
  initial q5: assert property (@(posedge c5) 1'b1 |=> reject_on (b5) 1'b1)
    $display("%0.3f q5 pass", $realtime); else $display("%0.3f q5 fail", $realtime);
  initial q6: assert property (@(posedge c6) 1'b1 |=> accept_on (b6) 1'b0)
    $display("%0.3f q6 pass", $realtime); else $display("%0.3f q6 fail", $realtime);
  initial q7: assert property (@(posedge c7) 1'b1 |=> accept_on (b7) 1'b0)
    $display("%0.3f q7 pass", $realtime); else $display("%0.3f q7 fail", $realtime);
  initial q8: assert property (@(posedge c8) 1'b1 |=> accept_on (b8) 1'b0)
    $display("%0.3f q8 pass", $realtime); else $display("%0.3f q8 fail", $realtime);
  initial q9: assert property (@(posedge c9) 1'b1 |-> nexttime accept_on (b9) 1'b0)
    $display("%0.3f q9 pass", $realtime); else $display("%0.3f q9 fail", $realtime);
  initial q10: assert property (@(posedge c10) 1'b1 |=> (accept_on (b10) 1'b0) and 1'b1)
    $display("%0.3f q10 pass", $realtime); else $display("%0.3f q10 fail", $realtime);
  initial q11: assert property (@(posedge c11) 1'b1 |=> not accept_on (b11) 1'b1)
    $display("%0.3f q11 pass", $realtime); else $display("%0.3f q11 fail", $realtime);
  initial begin #5 c1 = 1; #3 b1 = 0; #7 c1 = 0; #10 c1 = 1; end
  initial begin #105 c2 = 1; b2 = 1; #3 b2 = 0; #7 c2 = 0; #10 c2 = 1; end
  initial begin #205 c3 = 1; b3 = 0; #10 c3 = 0; #10 c3 = 1; end
  initial begin #305 c4 = 1; #3 b4 = 0; #7 c4 = 0; #10 c4 = 1; end
  initial begin #405 c5 = 1; #3 b5 = 0; #7 c5 = 0; #10 c5 = 1; end
  initial begin #505 c6 = 1; #0.001 b6 = 0; #9.999 c6 = 0; #10 c6 = 1; end
  initial begin #605 c7 = 1; #0.001 b7 = 1; b7 = 0; #9.999 c7 = 0; #10 c7 = 1; end
  initial begin #705 c8 = 1; #0.001 b8 = 1; #9.999 c8 = 0; #10 c8 = 1; end
  initial begin #805 c9 = 1; #0.001 b9 = 0; #9.999 c9 = 0; #10 c9 = 1; end
  initial begin #905 c10 = 1; #3 b10 = 0; #7 c10 = 0; #10 c10 = 1; end
  initial begin #1005 c11 = 1; #3 b11 = 0; #7 c11 = 0; #10 c11 = 1; end
  initial #1100 $finish;
endmodule
