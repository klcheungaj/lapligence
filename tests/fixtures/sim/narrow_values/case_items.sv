// Case statements whose selector holds X or Z: case, casez and casex with
// known items (a switch on a known selector, compares otherwise) and with
// items holding X, Z or ? bits (compared on every run), plain and qualified
// by unique, unique0 or priority, at 1, 4, 6, 7, 33 and 64 bits, unsigned
// and signed. On the compact backend a constant item is compared with both
// planes of the selector in line; the expected output is the IEEE 1800-2009
// result either way (see readme.md).
module tb;
  int r;
  logic [3:0] s4;

  function automatic int known_case(input logic [6:0] s);
    case (s)
      7'd0: return 0;
      7'd5, 7'd6: return 1;
      7'd127: return 2;
      default: return 9;
    endcase
  endfunction

  function automatic int known_casez(input logic [6:0] s);
    casez (s)
      7'd0: return 0;
      7'd5, 7'd6: return 1;
      7'd127: return 2;
      default: return 9;
    endcase
  endfunction

  function automatic int known_casex(input logic [6:0] s);
    casex (s)
      7'd0: return 0;
      7'd5, 7'd6: return 1;
      7'd127: return 2;
      default: return 9;
    endcase
  endfunction

  function automatic int wild_case(input logic [3:0] s);
    case (s)
      4'b1x0z: return 0;
      4'b10?1: return 1;
      4'b0110: return 2;
      default: return 9;
    endcase
  endfunction

  function automatic int wild_casez(input logic [3:0] s);
    casez (s)
      4'b1??0: return 0;
      4'b0?1?: return 1;
      4'bx1x1: return 2;
      default: return 9;
    endcase
  endfunction

  function automatic int wild_casex(input logic [3:0] s);
    casex (s)
      4'b1xx0: return 0;
      4'b0z1?: return 1;
      4'b0101: return 2;
      default: return 9;
    endcase
  endfunction

  function automatic int one(input logic s);
    case (s)
      1'b0: return 0;
      1'b1: return 1;
      1'bx: return 2;
      default: return 3;
    endcase
  endfunction

  function automatic int one_z(input logic s);
    casez (s)
      1'b0: return 0;
      1'b1: return 1;
      default: return 3;
    endcase
  endfunction

  function automatic int signed6(input logic signed [5:0] s);
    casez (s)
      -6'sd1: return 1;
      6'sd5: return 2;
      6'sb1?0???: return 3;
      default: return 9;
    endcase
  endfunction

  function automatic int wide33(input logic [32:0] s);
    casez (s)
      33'h1_0000_0000: return 1;
      33'd5: return 2;
      default: return 9;
    endcase
  endfunction

  function automatic int wide64(input logic [63:0] s);
    casex (s)
      64'hffff_ffff_ffff_ffff: return 1;
      64'h8000_0000_0000_000x: return 2;
      64'd5: return 3;
      default: return 9;
    endcase
  endfunction

  task automatic show7(input logic [6:0] s);
    $display("7 %b: %0d %0d %0d", s, known_case(s), known_casez(s), known_casex(s));
  endtask

  task automatic show4(input logic [3:0] s);
    $display("4 %b: %0d %0d %0d", s, wild_case(s), wild_casez(s), wild_casex(s));
  endtask

  // Violation reports go to the log; the arm taken is printed.
  task automatic qualified(input logic [3:0] s);
    r = 9;
    unique case (s)
      4'd1: r = 1;
      4'd2, 4'd3: r = 2;
    endcase
    $write("q %b: u%0d", s, r);
    r = 9;
    unique0 casez (s)
      4'b1???: r = 1;
      4'b?1??: r = 2;
    endcase
    $write(" u0z%0d", r);
    r = 9;
    priority casex (s)
      4'b1x0x: r = 1;
      4'b11xx: r = 2;
    endcase
    $write(" px%0d", r);
    r = 9;
    priority casez (s)
      4'd3: r = 1;
      4'd7: r = 2;
      default: r = 3;
    endcase
    $write(" pz%0d", r);
    r = 9;
    unique casex (s)
      4'd3: r = 1;
      4'd7: r = 2;
    endcase
    $display(" ux%0d", r);
  endtask

  initial begin
    show7(7'd5);
    show7(7'd127);
    show7(7'd8);
    show7(7'bxxxxxxx);
    show7(7'bzzzzzzz);
    show7(7'b000010z);
    show7(7'b000011x);
    show7(7'b11111z1);
    show7(7'bx111111);
    show4(4'b1x0z);
    show4(4'b10z1);
    show4(4'b0110);
    show4(4'b1000);
    show4(4'b0011);
    show4(4'b0101);
    show4(4'bx1x1);
    show4(4'b1z11);
    show4(4'bxxxx);
    show4(4'bzzzz);
    show4(4'b11x0);
    show4(4'b0x10);
    $display("1 %0d %0d %0d %0d", one(1'b0), one(1'b1), one(1'bx), one(1'bz));
    $display("1z %0d %0d %0d %0d", one_z(1'b0), one_z(1'b1), one_z(1'bx), one_z(1'bz));
    $display("6 %0d %0d %0d %0d %0d", signed6(-6'sd1), signed6(6'sd5), signed6(6'sb100111),
             signed6(6'sb11z111), signed6(6'sbx00101));
    $display("33 %0d %0d %0d %0d", wide33(33'h1_0000_0000), wide33(33'd5), wide33(33'h0_0000_000z),
             wide33({1'bx, 32'd5}));
    $display("64 %0d %0d %0d %0d %0d", wide64('1), wide64(64'h8000_0000_0000_0007), wide64(64'd5),
             wide64(64'hx000_0000_0000_0005), wide64(64'hzzzz_zzzz_zzzz_zzzz));
    qualified(4'b0001);
    qualified(4'b0011);
    qualified(4'b1100);
    qualified(4'b0111);
    qualified(4'b001x);
    qualified(4'b0z11);
    qualified(4'bx111);
    qualified(4'b1zzz);
    qualified(4'bxxxx);
    // A selector computed into a temporary.
    s4 = 4'b1x00;
    case (s4 ^ 4'b0011)
      4'b1x11: r = 1;
      4'b0011: r = 2;
      default: r = 3;
    endcase
    $display("t %0d", r);
    $finish;
  end
endmodule
