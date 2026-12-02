// A pattern identifier is a variable of the type of its position in the
// pattern: bound to a signed member it is signed, bound to an unsigned one it
// is not. The member it received was stored with the unsigned flag, so a
// signed identifier then compared, extended and shifted as unsigned. See
// readme.md.
module tb;
  typedef struct packed {
    logic [3:0] state;
    bit signed [3:0] count;
    logic signed [5:0] delta;
  } packed_t;
  typedef struct packed {
    packed_t inner;
    logic [7:0] tail;
  } nested_t;
  typedef union tagged {
    byte value;
    logic [7:0] raw;
  } tagged_t;
  packed_t p;
  nested_t n;
  tagged_t t;
  longint l;
  initial begin
    p = '{state: 4'hc, count: -4'sd2, delta: -6'sd5};
    if (p matches '{.st, .cnt, .dl}) begin
      l = cnt;
      $display("positional: %0d %0d %0d lt=%b%b%b ext=%0d asr=%0d %0d",
               st, cnt, dl, st < 0, cnt < 0, dl < 0, l, cnt >>> 1, dl >>> 1);
    end
    if (p matches '{delta: .named, state: 4'hc}) begin
      l = named;
      $display("named: %0d lt=%b ext=%0d", named, named < 0, l);
    end
    n = '{inner: p, tail: 8'h81};
    if (n matches '{inner: '{count: .deep}, tail: .tl}) begin
      l = deep;
      $display("nested: %0d %0d lt=%b ext=%0d", deep, tl, deep < 0, l);
    end
    case (p) matches
      '{state: 4'h0, count: .c0}: $display("case: wrong item %0d", c0);
      '{count: .c1, delta: .d1}: $display("case: %0d %0d sum=%0d", c1, d1, c1 + d1);
    endcase
    t = tagged value (-8'sd100);
    if (t matches tagged value .s) begin
      l = s;
      $display("tagged: %0d lt=%b ext=%0d", s, s < 0, l);
    end
    $finish;
  end
endmodule
