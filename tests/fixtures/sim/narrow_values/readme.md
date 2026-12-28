# Narrow values

`sim_narrow_values` runs these inputs through the CLI in both optimizer modes
and on every value backend. A model computes an expression whose operands and
result are at most 64 bits natively when no operand has an X or Z bit, and
with the four-state routines otherwise (`src/sim/emit_c/owned/narrow.rs`); the
expected output is the IEEE 1800-2009 value either way. Both outputs equal the
reference simulator's. Clause lines are from `SystemVerilog-1800-2009.txt`.

`unknown_operands.sv` prints every lowered operator on 8-bit operands, first
known, then with X or Z in an operand, a shift count, an index and a selector.

- 11.4.2 L14585-14586: "For the arithmetic operators, if any operand bit value
  is the unknown value x or the high-impedance value z, then the entire result
  value shall be x." (`add`, `sub`, `mul`, `neg` are all X.)
- 11.4.8 L14902-14905: "The bitwise operators shall perform bitwise
  manipulations on the operands; that is, the operator shall combine a bit in
  one operand with its corresponding bit in the other operand to calculate 1
  bit for the result. Table 11-11 through Table 11-15 show the results for
  each possible calculation." (`and` of X with 0 is 0, `or` of X with 1 is 1.)
- 11.4.4 L14720-14722: "An expression using these relational operators shall
  yield the scalar value 0 if the specified relation is false or the value 1
  if it is true. If either operand of a relational operator contains an
  unknown (x) or high-impedance (z) value, then the result shall be a 1-bit
  unknown value (x)."
- 11.4.5 L14794-14795: "For the logical equality and logical inequality
  operators (== and !=), if, due to unknown or high-impedance bits in the
  operands, the relation is ambiguous, then the result shall be a 1-bit
  unknown value (x)." (`eq` is 0 in "x in b": known bits already differ.)
- 11.4.10 L15088-15093: "The logical right shift shall fill the vacated bit
  positions with zeros. The arithmetic right shift shall fill the vacated bit
  positions with zeros if the result type is unsigned. It shall fill the
  vacated bit positions with the value of the most significant (i.e., sign)
  bit of the left operand if the result type is signed. If the right operand
  has an x or z value, then the result shall be unknown. The right operand is
  always treated as an unsigned number and has no effect on the signedness of
  the result." (`ashr` of `z101_1010` fills with Z.)
- 11.5.1 L15738-15740: "If the bit-select is out of the address bounds or the
  bit-select is x or z, then the value returned by the reference shall be x."
  and L15786-15788: "Part-selects that are partially out of range shall, when
  read, return x for the bits that are out of range" (`idx=xx0` at index 7).
- 11.4.11 L15149-15151: "If cond_predicate evaluates to an ambiguous value (x
  or z), then both the first expression and the second expression shall be
  evaluated, and their results shall be combined bit by bit using Table 11-20
  to calculate the final result" (`mux=0x0x1x1x`, and the arms' common value
  when they are equal).
- 6.11.2 L5489-5490: "When a 4-state value is automatically converted to a
  2-state value, any unknown or high-impedance bits shall be converted to
  zeros." (`two`.)

`unknown_forms.sv` prints, at 1, 32, 33, 63 and 64 bits, every operator the
exact branch of a tree computes from both planes of its leaves on the compact
backend (`src/sim/emit_c/owned/narrow/xforms.rs`; the legacy backend calls the
four-state routines, and both print the expected output), with X and Z in
operands, selectors, shift counts and indices, and the values reach a printed
temporary, a condition, blocking (also two-state), combinational and
nonblocking stores and a function's local. The clauses of `unknown_operands.sv`
above apply (11.4.2, 11.4.4, 11.4.5, 11.4.8, 11.4.10, 11.4.11, 11.5.1,
6.11.2), and:

- 11.4.5 L14797-14800: "For the case equality and case inequality operators
  (=== and !==), the comparison shall be done just as it is in the procedural
  case statement (see 12.5). Bits that are x or z shall be included in the
  comparison and shall match for the result to be considered equal. The
  result of these operators shall always be a known value, either 1 or 0."
  (`ceq`, `cne`.)
- 11.4.6 L14825-14828: "The wildcard equality operator (==?) and inequality
  operator (!=?) treat X and Z values in a given bit position of their right
  operand as a wildcard. X and Z values in the left operand are not treated as
  wildcards. A wildcard bit matches any bit value (0, 1, Z, or X) in the
  corresponding bit of the left operand being compared against it. Any other
  bits are compared as for the logical equality and logical inequality
  operators." (`weq`, `wne`.)
- 11.4.7 L14845-14847: "The result of the evaluation of a logical operation
  shall be 1 (defined as true), 0 (defined as false), or, if the result is
  ambiguous, the unknown value (x)." (`land`, `lor`, `impl`, `eqv`.)
- 11.4.9 L14995-14998: "The unary reduction operators shall perform a bitwise
  operation on a single operand to produce a single-bit result."
  (`rand` ... `rxnor`.)
- 6.24.1 L7302-7303: "If the casting type is a constant expression with a
  positive integral value, the expression in parentheses shall be padded or
  truncated to the size specified." (`cast`, `scast`, `ncast`, `s8cast`.)
- 11.5.1 L15786-15788 (quoted above): `idx` and `nidx` read an 8-bit vector
  at index 0 with `-: 2`, partly below the vector, and `widx` a 100-bit one.

The expected output is that of a trusted commercial simulator. The fixture
avoids two cases where its output departs from those clauses: an indexed part
select wider than a one-bit vector, and a conditional with an X or Z selector
stored into a two-state variable.

`shapes_and_selects.sv` checks widths and signs at the edges of the lowering.

- 11.6.1 L16015: "i op j, where op is: ... max(L(i),L(j))"; 11.8.1
  L16207-16209: "If any operand is unsigned, the result is unsigned,
  regardless of the operator. If all operands are signed, the result will be
  signed, regardless of operator, except when specified otherwise." (`signs`:
  the signed one-bit 1 is -1 only next to a signed operand; `order`.)
- 11.8.1 L16191-16192 and L16201: "Bit-select results are unsigned, regardless
  of the operands. Part-select results are unsigned, regardless of the
  operands even if the part-select specifies the entire vector." and
  "Concatenate results are unsigned, regardless of the operands."
- 11.4.10 (lines above): a count at or past the width shifts every bit out;
  `-8'sd1` as a count is 255.
- 11.5.1 (lines above): `wide[idx]`, `wide[idx +: 8]` and `wide[idx -: 8]` at
  60 (inside), 96 (partly outside: `xf`), 100 and -1 (outside), and after bit
  70 became X.
- 11.4.2 L14531-14532: "For the division or modulus operators, if the second
  operand is a zero, then the entire result value shall be x."
- `sum` adds forty 6-bit operands `(5 i + 3) mod 64` in a 12-bit context
  (11.6.1): 1204. The expression is deeper than one native tree.
- 6.11.2 L5487-5490: "Automatic type conversions from a smaller number of bits
  to a larger number of bits involve zero extensions if unsigned or sign
  extensions if signed. Automatic type conversions from a larger number of
  bits to a smaller number of bits involve truncations of the most
  significant bits (MSBs). When a 4-state value is automatically converted to
  a 2-state value, any unknown or high-impedance bits shall be converted to
  zeros." (`assign`.)

`signed_storage_writers.sv`, `signed_pattern_targets.sv` and
`signed_pattern_bindings.sv` are the cases of three defects the native
lowering exposed: storage declared signed held a descriptor with the unsigned
flag after some writes, and every later read took the flag from the
descriptor. The first output equals the reference simulator's; the reference
does not accept an assignment pattern on the left-hand side, nor implement
`matches` patterns, so the other two are derived from the clauses below.

- 6.11.3 L5494-5495: "The data types byte, shortint, int, integer, and
  longint default to signed." (and `logic signed [6:0]` is declared signed):
  an element of such an array is negative when its sign bit is set, extends
  with it and shifts it in (`lt`, `ext`, `asr`).
- 13.5.2 L19103-19104: "Arguments passed by reference are not copied into the
  subroutine area, rather, a reference to the original argument is passed to
  the subroutine." and 7.12.2 L9356: "reverse() reverses the order of the
  elements in the array." (`reversed`: the elements of `b` are still `byte`.)
- 10.9 L13567-13568 and L13573: "When an assignment pattern is used as the
  left-hand side of an assignment-like context, the positional notation shall
  be required; and each member expression shall have a bit-stream data type
  that is assignment compatible with and has the same number of bits as the
  data type of the corresponding element on the right-hand side." (`pattern`:
  `first` and `second` receive seven bits each and keep their type.)
- 12.6 L17779-17780: "Each pattern identifier is implicitly declared as a new
  variable within the pattern's scope, with the unique type that it shall have
  based on its position in the pattern." and L17788-17789: "If the match
  succeeds, the pattern identifiers are bound to the corresponding members
  from V, using ordinary procedural assignment." (`bindings`: `cnt`, `dl`,
  `named`, `deep` take the signed members' types and `st`, `tl` the unsigned
  ones'.) L17806-17810: a tagged union pattern matches "the member value of
  the tagged union" and "In structure patterns with named members, the
  textual order of members does not matter, and members can be omitted."
  12.6.1 L17836-17837: "the value V shall match the pattern (and the pattern
  identifiers are assigned the corresponding member values in V)" (`case`).
  6.11.3 L5506: "The data types byte, shortint, int, integer, and longint
  default to signed." (`tagged`: the `byte` payload is -100.)

`narrow_owners.sv` covers what a narrow value costs besides its operations
(`src/sim/emit_c/storage.md`, "Narrow owners"): locals initialized with one
store, two-state locals read without an unknown test, and whole element reads
borrowed in place. `--vpi` and `--wave` builds print the same.

- 10.5 L13275-13277: "The variable declaration assignment is a special case of
  procedural assignment as it assigns a value to a variable." (`inits`: the
  literal is cast as an assignment casts it, `8'shF0` into 16 bits is
  `fff0`.) 6.8 L5307 and Table 6-7: a 4-state local without an initializer
  is X, a 2-state one 0 (`x`, `loop`).
- 6.11.2 L5489-5490 (lines above): `2s`, the X and Z bits stored into `int`
  and `bit` locals and their selects read as 0.
- 7.4.6 L8234-8237: "If an index expression is out of the address bounds or
  if any bit in the address is X or Z, then the index shall be invalid. The
  result of reading from an array with an invalid index shall return the
  default uninitialized value for the array element type. Writing to an array
  with an invalid index shall perform no operation." (`oor`, `r9`, `rx`,
  `rxi`, `m`, `big`: an array of more than 4096 cells, `arr`: a function's
  automatic array.)

`cell_reads.sv` reads whole elements of 1 to 64 bits through run-time,
out-of-range and unknown indices in the lanes of a generate loop, bodies their
siblings share, which put the cell's words (or the default) into a temporary
instead of copying the descriptor, and tests signals, elements and locals
holding known, X and Z bits as conditions, whose truth is read from their
words (`src/sim/emit_c/storage.md`, "Narrow owners"). A value with a known 1
bit is true, X and Z bits alone are not; an ambiguous selector merges both
arms. The two-state array is read only through known indices (the expected
output is that of a trusted commercial simulator, which reads a two-state
array through an index with X or Z bits as if they were 0).

- 12.4 L17129-17130: "If the cond_predicate expression evaluates to true (that
  is, has a nonzero known value), the first statement shall be executed. If it
  evaluates to false (that is, has a zero value or the value is x or z), the
  first statement shall not execute." (`if`, `loc`, `two`, `while`, `hits`.)
- 11.4.11 L15149-15150: "If cond_predicate evaluates to an ambiguous value (x
  or z), then both the first expression and the second expression shall be
  evaluated, and their results shall be combined bit by bit using Table 11-20"
  (`mux=01xx`).
- 7.4.6 L8235-8237 (quoted above): the lanes' reads at index 5 and through
  `3'bx01` are the elements' defaults.

`narrow_wakeups.sv` counts the wakeups of narrow variables written with X, Z
and known values by blocking, nonblocking and element writes.

- 9.4.2 L11807-11809: "An implicit event shall be detected on any change in
  the value of the expression." (`wakes 5 2 3 4 4`: a write of the value the
  variable holds, X or Z included, is no change.)

`part_stores.sv` stores 1 to 64 bits into bit selects, constant and indexed
parts (`+:` and `-:`) of variables, an automatic function's local, a cell of
an unpacked array, a two-state vector, vectors declared `[W+4:5]` and
`[0:W-1]` and a combinational member's output, each of 1, 8, 32, 33, 64, 65,
128, 129 and 300 bits, at offsets inside, partly below, partly above and
wholly outside the target, at X and Z offsets and through `longint` and
70-bit indices (`src/sim/emit_c/owned/stores.rs`, `llg_ba_bits_v`). Each
instance runs in its own time slot. The output equals the trusted commercial
simulator's (397 lines).

- 11.5.1 L15784-15788: "A part-select that addresses a range of bits that are
  completely out of the address bounds of the vector, packed array, packed
  structure, parameter or concatenation, or a part-select that is x or z
  shall yield the value x when read and shall have no effect on the data
  stored when written. Part-selects that are partially out of range shall,
  when read, return x for the bits that are out of range and shall, when
  written, only affect the bits that are in range." (every `up=`/`dn=` line;
  `off=xz` changes nothing.)
- 11.5.1 L15738-15740 states only that an out-of-range or unknown bit select
  reads x; a write of one changes nothing, as 7.4.6 L8237 (above) states for an
  array (`bits`).
- 9.4.2 L11807-11809 (above): `changed=` counts the events of the two
  variables a store writes; a store of the bits they hold, or outside them, is
  no change.
- The cases leave out what S07-D7 (`docs/lrm_decisions.md`) decides against
  that simulator: index values beyond 32 bits (it uses their low 32 bits) and
  X or Z offsets into a two-state vector or a one-bit vector (it writes bit
  0). Values beyond 32 bits are `S07-D7_wide_index_invalid`'s.

`case_items.sv` runs `case`, `casez` and `casex` statements whose selector
holds X or Z bits, with known items (picked by value on a known selector) and
with items holding X, Z or `?` bits, plain and qualified by `unique`,
`unique0` and `priority`, at 1, 4, 6 (signed), 7, 33 and 64 bits and on a
selector computed into a temporary. On the compact backend a constant item
is compared with both planes of the selector in line (`LLG_NX_SAME`,
`LLG_NX_CASEZ`, `LLG_NX_CASEX`), and an exact case of known items compares
none once the selector has an X or Z bit. The output equals the trusted
commercial simulator's and follows from the clauses below; the violation
reports go to the log.

- 12.5 L17502-17503: "In a case_expression comparison, the comparison only
  succeeds when each bit matches exactly with respect to the values 0, 1, x,
  and z." (`7 xxxxxxx: 9 ...`: no known item matches an X or Z selector;
  `4 1x0z: 0`, `1 ... 2 3`: items with X or Z bits match the same bits.)
- 12.5.1 L17556-17558: "Do-not-care values (z values for casez, z and x
  values for casex) in any bit of either the case_expression or the
  case_items shall be treated as do-not-care conditions during the
  comparison, and that bit position shall not be considered." (`7 zzzzzzz: 9
  0 0`, `7 000011x: 9 9 1`, `4 x1x1: 9 2 1`, `1z ... 3 0`: an X selector bit
  is no wildcard for `casez`.)
- 12.5.3 L17624: "A priority-case shall act on the first match only." and
  L17630-17633: "Unique-case and unique0-case are violated if more than one
  case_item is found to match the case_expression. The implementation shall
  issue a violation report and execute the statement associated with the
  matching case_item that appears first in the case statement" (`q 1100:
  ... u0z1`); L17643-17647: "If the case is qualified as priority or unique,
  the simulator shall issue a violation report if no case_item matches. [...]
  If the case is qualified as unique0, the implementation shall not issue a
  violation report if no case_item matches." (`u9`, `px9`, `ux9`.)

`alias_leaves.sv` reads ports bound to parts of resolved nets (a run of one
net's bits, and bits of two nets joined) in `&&`, `||`, conditionals, joins,
selects at run-time indices, a part of a 70-bit port and an addition stored
into an `int`, as nothing, one and both of two conflicting drivers drive them
and as the conditions turn X. A narrow tree reads such a port's value in
place (`src/sim/emit_c/evaluation.md`, "Narrow trees"). The output equals the
trusted commercial simulator's.

- 6.7 L5199: "The default initialization value for a net shall be the value
  z. Nets with drivers shall assume the output value of their drivers." and
  6.6.1 L4770-4771: "Logical conflicts from multiple sources of the same
  strength on a wire or a tri net result in x (unknown) values." (`bus=`.)
- 23.3.3.7 L41596-41597 (see `../net_partition/readme.md`): each port and
  the bits of the nets it is bound to show one value.
- 11.4.7 L14845-14847 and 11.4.11 L15149-15151 (lines above): `&&` and `||`
  of an unknown operand are X unless the other decides them (`3`: `1 0`,
  `5`: `x x`), and an X condition merges both arms (`0xx1`).
- 6.11.2 L5489-5490 (lines above): `count`, an `int`, is 0 while the port is
  X or Z.

`two_state_values.sv` converts four-state values with X and Z bits to
two-state ones: as arguments and results of functions returning `int` and
`bit [63:0]`, through casts, by stores to two-state variables of 1, 32, 33
(signed), 63 (signed) and 64 bits and of known constants. On the compact
backend a narrow conversion takes the in-line form (`LLG_NX_K`), and a value
converted already is not converted again. The output equals the trusted
commercial simulator's.

- 6.11.2 L5489-5490 (lines above): every X and Z bit becomes 0 (`calls 0 30
  0`: `twice(a)` of `32'h0000_00zx` is 0; `stores 0 00000100 ...`).
- 6.24.1 L7276-7277: "If the expression is assignment compatible with the
  casting type, then the cast shall return the value that a variable of the
  casting type would hold after being assigned the expression." (`int'(sa)`
  is `-4081`, the signed value of `32'shffff_f00f`.)

`short_circuits.sv` evaluates `&&`, `||` and `->` whose right operand has
effects (a function that counts its calls, `$urandom_range` of one value, a
queue's `size()`), with left operands of 1 and 4 bits that are 0, 1, X and
Z; it prints the results, stores them into 4-state and two-state variables,
tests them in `if` conditions, and puts calls, system functions and queue
methods first in comparisons and sums. `count` shows when the right operand
ran. On the compact backend the operands are combined in line
(`src/sim/emit_c/evaluation.md`, "Narrow trees"). The output equals the
trusted commercial simulator's.

- 11.4.7 L14847-14848: "The result of the evaluation of a logical operation
  shall be 1 (defined as true), 0 (defined as false), or, if the result is
  ambiguous, the unknown value (x)." (`and 2 ... r=x`, `or 2 ... r=1`.)
- 11.4.7 L14853-14854: "The logical implication expression1 –> expression2 is
  logically equivalent to (!expression1 || expression2)" (`impl 0 ... r=1`
  without a call; `impl 2`: the X left operand runs the call.)
- 11.4.7 L14896-14899: "The first operand expression shall always be
  evaluated. — For &&, if the first operand value is logically false then the
  second operand shall not be evaluated. — For ||, if the first operand value
  is logically true then the second operand shall not be evaluated." (`and 0`
  keeps `count`; `and 2` and `and 3`, X and Z, increment it.)
- 6.11.2 L5489-5490: "When a 4-state value is automatically converted to a
  2-state value, any unknown or high-impedance bits shall be converted to
  zeros." (`and-bit 2 ... b=0`.)
- 12.4 L17129-17131: "If the cond_predicate expression evaluates to true
  (that is, has a nonzero known value), the first statement shall be
  executed. If it evaluates to false (that is, has a zero value or the value
  is x or z), the first statement shall not execute." (`if-and 2 not
  taken`.)
- 18.13.2 L31047: "The function shall return an unsigned integer in the range
  of maxval ... minval." (`$urandom_range(3, 3)` is 3.) 7.10.2.1 L9080: "The
  size() method returns the number of items in the queue." (`size 2 ...
  r=0`.)

`condition_temporaries.sv` tests conditions on values a model first copies
into temporaries: cells of arrays read in the bodies of a generate loop,
results of narrow operators that a short circuit tests, conditional
operators whose condition holds X, ports bound to parts of a resolved net
passed to functions, and sampled values in a concurrent assertion. The
reference also prints its own message for each failed assertion (file, line
and the offending expression), which is not part of the expected output; the
rest equals the trusted commercial simulator's.

- 12.4 L17129-17131 (lines above): an X or Z cell is false (`seen=... 100
  000` at 10: `flags[2]` is X, `flags[3]` Z).
- 11.4.11 L15149-15150: "If cond_predicate evaluates to an ambiguous value (x
  or z), then both the first expression and the second expression shall be
  evaluated, and their results shall be combined bit by bit" (`pick=00xx
  calls=4` at 30.)
- 16.9.3 L22696: "$stable returns true if the value of the expression did
  not change." and 16.13.6 L24612-24613: "If there is no match of the
  antecedent sequence_expr from a given start point, then evaluation of the
  implication from that start point succeeds" (failures at 15 and 25 only.)
- 16.12 L24235: "A bit with value X or Z is not counted towards the number
  of ones." (`$countones`: `u0: 2` at 30.) 6.7 L5199 and 6.6.1 L4770-4771
  (lines above): `bus=zz10x110`.
