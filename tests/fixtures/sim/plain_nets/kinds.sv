// A delay, a drive strength, a driver of only some bits and a net kind other
// than wire and tri keep a net resolved; each shows the effect of what it
// declares. The tri beside them has one driver like a wire.
module tb;
  reg a, en;
  wire d1;
  assign #1 d1 = a;
  wire #1 d2;
  assign d2 = a;
  wire wk;
  assign (weak0, weak1) wk = a;
  wire [3:0] part;
  assign part[1:0] = {a, ~a};
  wire [1:0] hi, lo;
  assign {hi, lo[0]} = {a, a, a};
  tri0 p0;
  assign p0 = en ? a : 1'bz;
  tri1 p1;
  assign p1 = en ? a : 1'bz;
  supply0 s0;
  assign s0 = a;
  wand wa;
  assign wa = en ? a : 1'bz;
  tri u;
  assign u = a;
  initial begin
    a = 1'b0;
    en = 1'b1;
    #2 $display("2 d1=%b d2=%b wk=%v part=%b hi=%b lo=%b p0=%b p1=%b s0=%b wa=%b u=%b",
                d1, d2, wk, part, hi, lo, p0, p1, s0, wa, u);
    a = 1'b1;
    $display("2+ d1=%b d2=%b", d1, d2);
    #2 $display("4 d1=%b d2=%b wk=%v part=%b hi=%b lo=%b p0=%b p1=%b s0=%b wa=%b u=%b",
                d1, d2, wk, part, hi, lo, p0, p1, s0, wa, u);
    en = 1'b0;
    #1 $display("5 p0=%b p1=%b wa=%b", p0, p1, wa);
    $finish;
  end
endmodule
