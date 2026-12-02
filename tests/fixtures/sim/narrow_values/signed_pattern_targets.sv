// Each member of an assignment pattern on the left-hand side receives its
// bits of the right-hand side with its own type: a signed target stays
// signed. The slice assigned to it was stored as an unsigned value, so the
// target then compared, extended and shifted as unsigned. See readme.md.
module tb;
  typedef logic signed [6:0] lane_t;
  typedef struct { lane_t a; lane_t b; } pair_t;
  lane_t first, second;
  pair_t value;
  longint l;
  initial begin
    value = '{a: -7'sd1, b: 7'sd3};
    '{first, second} = value;
    l = first;
    $display("pattern: %0d %0d lt=%b ext=%0d asr=%0d", first, second, first < 0, l, first >>> 1);
    value = '{a: 7'sd9, b: -7'sd64};
    '{first, second} = value;
    l = second;
    $display("pattern: %0d %0d lt=%b ext=%0d asr=%0d", first, second, second < 0, l, second >>> 2);
    $finish;
  end
endmodule
