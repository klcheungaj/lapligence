`timescale 1ns / 1ns
// A pattern identifier has the type of its position in the pattern, signed
// for a signed member, also when the source keeps one column per member
// because it is beyond packed capacity (a record with a member array of more
// than 4096 cells, a tagged union with a 2^20-bit member) and for a signed
// element of an unpacked array member. The unsigned member stays unsigned.
// IEEE 1800-2009 12.6, 12.6.1. See readme.md.
module tb;
  typedef struct packed { logic [3:0] u; logic signed [3:0] s; } ps_t;
  typedef struct {
    logic [7:0] big [0:4096];
    bit signed [3:0] cnt;
    logic signed [5:0] dl;
    logic [3:0] st;
    ps_t pk;
    byte sa [0:3];
    byte bigs [0:4096];
  } rec_t;
  typedef struct { rec_t inner; shortint tail; } outer_t;
  typedef union tagged { byte value; logic [7:0] table_ [0:131071]; } tu_t;
  rec_t r;
  outer_t o;
  tu_t t;
  longint l;
  function automatic longint local_binding(rec_t v);
    if (v matches '{cnt: .lc, sa: .la})
      return lc + la[2];
    return 0;
  endfunction
  initial begin
    r.cnt = -4'sd2;
    r.dl = -6'sd5;
    r.st = 4'hc;
    r.pk = '{u: 4'h9, s: -4'sd3};
    r.sa = '{-8'sd1, 8'sd2, -8'sd3, 8'sd4};
    r.bigs[0] = -8'sd7;
    r.bigs[4096] = 8'sd5;
    if (r matches '{big: .*, cnt: .c, dl: .d, st: .s, pk: .p, sa: .a, bigs: .b}) begin
      l = c;
      $display("members: %0d %0d %0d lt=%b%b%b ext=%0d asr=%0d %0d", c, d, s, c < 0, d < 0,
               s < 0, l, c >>> 1, d >>> 1);
      $display("packed member: %0d %0d lt=%b", p.s, p.u, p.s < 0);
      l = a[0];
      $display("small array: %0d %0d lt=%b ext=%0d asr=%0d", a[0], a[2], a[0] < 0, l, a[2] >>> 1);
      l = b[0];
      $display("large array: %0d %0d lt=%b ext=%0d", b[0], b[4096], b[0] < 0, l);
    end
    if (r matches '{cnt: .c2, pk: '{s: .ps, u: .pu}}) begin
      l = ps;
      $display("nested packed: %0d %0d %0d lt=%b ext=%0d", c2, ps, pu, ps < 0, l);
    end
    if (r matches .whole) begin
      l = whole.cnt;
      $display("whole: %0d %0d lt=%b ext=%0d", whole.cnt, whole.sa[2], whole.cnt < 0, l);
    end
    o.inner = r;
    o.tail = -16'sd300;
    if (o matches '{inner: '{cnt: .dc, sa: .da}, tail: .tl}) begin
      l = tl;
      $display("nested: %0d %0d %0d lt=%b%b ext=%0d", dc, da[2], tl, dc < 0, tl < 0, l);
    end
    case (r) matches
      '{cnt: .k, dl: .m} &&& (k + m < 0): $display("case: %0d %0d sum=%0d", k, m, k + m);
      default: $display("case: default");
    endcase
    $display("automatic: %0d", local_binding(r));
    t = tagged value (-8'sd100);
    if (t matches tagged value .v) begin
      l = v;
      $display("tagged: %0d lt=%b ext=%0d", v, v < 0, l);
    end
    $finish;
  end
endmodule
