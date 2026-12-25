// Decision S24-D2 (four-state members and elements): inside a %p pattern an
// integral member or element prints as it would unformatted, its decimal
// digits alone, two-state or four-state, packed vector or integer type: an
// unknown or high-impedance value follows the decimal rules (a lone x or z
// when every bit is, X or Z when some are, X when bits of both kinds are). A
// packed structure member prints as a pattern of its members, and an enum
// member whose value names no constant prints by its base type.
//
// IEEE 1800-2009 21.2.1.7 (SystemVerilog-1800-2009.txt L36405-36406): "An
// unpacked data type is traversed until reaching a singular data type. Each
// element that is a singular type shall print its value as follows:"
// L36408: "A packed structure data type shall print its value as an
//   assignment pattern with named elements."
// L36410-36411: "An enumerated data type shall print its value as an
//   enumeration name if the value is valid for that type. Otherwise the value
//   shall print according to the base type of the enumeration."
// L36415: "All other singular data types shall print their values as they
//   would unformatted."
// 21.2.1.2 (L35976-35977): "Any expression argument that has no
//   corresponding format specification is displayed using the default
//   decimal format in $display and $write"
// 21.2.1.4 (L36225-36230): "If all bits are at the unknown value, a single
//   lowercase x character is displayed. If all bits are at the
//   high-impedance value, a single lowercase z character is displayed. If
//   some, but not all, bits are at the unknown value, the uppercase X
//   character is displayed. If some, but not all, bits are at the
//   high-impedance value, the uppercase Z character is displayed, unless
//   there are also some bits at the unknown value, in which case the
//   uppercase X character is displayed."
//
// Some simulators print a packed vector member or element in hexadecimal
// with a 'h prefix ('h0, 'hxx, 'hX0) and an enum member that names no
// constant as nothing; both depart from L36410-36411 and L36415.
module tb;
  typedef enum logic [1:0] {E0, E1, E2} e_t;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } pk_t;
  typedef struct {
    logic       l1;
    logic [7:0] l8;
    logic [3:0] l4;
    reg   [5:0] r6;
    integer     ig;
    bit   [7:0] b8;
    logic signed [7:0] ls8;
    e_t         en;
    pk_t        pk;
  } s_t;
  s_t s;
  logic [7:0] la[2];
  bit [7:0] ba[2];
  integer ia[2];
  logic [7:0] lq[$];
  initial begin
    $display("A %p", s);
    s.l1 = 1'b0; s.l8 = 8'h0; s.l4 = 4'h5; s.r6 = 6'd9; s.ig = 3; s.b8 = 8'd7;
    s.ls8 = -4; s.en = E1; s.pk = 8'h3c;
    $display("B %p", s);
    s.l8 = 8'bxxxx_0001; s.l4 = 4'bzzzz; s.r6 = 6'bxx_zz00; s.ig = 'x; s.ls8 = 8'bx000_0000;
    s.en = e_t'(2'bx1); s.pk = 8'bx1z0_0000;
    $display("C %p", s);
    s.l8 = 8'bxxxx_xxxx; s.l1 = 1'bz; s.en = e_t'(2'd3);
    $display("D %p", s);
    $display("E %p %p %p", la, ba, ia);
    la[0] = 8'h12; la[1] = 8'bx; ba[0] = 8'hff; ia[0] = 5; lq.push_back(8'h7); lq.push_back(8'bz);
    $display("F %p %p %p %p", la, ba, ia, lq);
    $finish;
  end
endmodule
