// Signed storage keeps its sign whoever wrote it. A write through a part of
// a composite reference (an array passed by `ref`, or copied out of a static
// function's output) stored an unsigned value into a signed element, so the
// element then compared, extended and shifted as unsigned. See readme.md.
module tb;
  typedef logic signed [6:0] lane_t;
  int v [4]; longint l;
  byte b [0:2];
  lane_t rows [2];
  function automatic void reverse_ref(ref byte values [0:2]);
    values.reverse();
  endfunction
  function void retained(output lane_t out [2]);
    out[0] = -7'sd5; out[1] = 7'sd6;
  endfunction
  initial begin
    v[3] = 7; v[2] = -2; v[1] = 5; v[0] = -9;
    v.sort();
    l = v[0];
    $display("sorted: %0d %0d %0d %0d lt=%b ext=%0d asr=%0d",
             v[0], v[1], v[2], v[3], v[0] < 0, l, v[0] >>> 1);
    b[0] = -8'sd7; b[1] = 8'sd8; b[2] = -8'sd9;
    reverse_ref(b);
    l = b[0];
    $display("reversed: %0d %0d %0d lt=%b ext=%0d asr=%0d",
             b[0], b[1], b[2], b[0] < 0, l, b[0] >>> 1);
    rows = '{default: -7'sd2};
    l = rows[1];
    $display("default: %0d lt=%b ext=%0d", rows[1], rows[1] < 0, l);
    retained(rows);
    l = rows[0];
    $display("output: %0d %0d lt=%b ext=%0d asr=%0d",
             rows[0], rows[1], rows[0] < 0, l, rows[0] >>> 1);
    $finish;
  end
endmodule
