# simb-defects-3: defects left open by the previous batches

Reduced cases, one group per defect. Every `.out` file is the output of an
industry-standard simulator on the same source, except
`signed_column_bindings.out` (section 5). Positive sources run through the
public CLI in both optimizer modes and, where it changes the generated model,
with `--vpi` ([suite](../../../../sim_feature_completion/ki_simb_defects_3.rs)).
The CI sanitizer job (ASan and UBSan, GCC and Clang) runs this suite. Line
numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`, or to
`Verilog-1364-2001.txt` where marked.

## 1. Constant selects with unknown bits drive nothing (SB-D5)

`assign n[UNKNOWN] = a;` with `UNKNOWN = 2'bx1` stopped with CODEGEN-001:
a net driver had no form for a select that writes no bit. The driver now
contributes nothing to its net, for bit-selects, indexed part-selects,
packed dimension indices and net-array element indices; a net bit no other
driver drives stays `z` instead of starting at `x`. The frontend rejected an
indexed part-select with such a constant base (`IndexValueInvalid`); it now
warns as for a bit-select (`IndexOOB`) and types the select like one with a
run-time base.

- 11.5.1 L15738-15740: "If the bit-select is out of the address bounds or
  the bit-select is x or z, then the value returned by the reference shall be
  x."
- 11.5.1 L15785-15786: "a part-select that is x or z shall yield the value x
  when read and shall have no effect on the data stored when written."
- 7.4.6 L8235-8237: "If an index expression is out of the address bounds or
  if any bit in the address is X or Z, then the index shall be invalid. [...]
  Writing to an array with an invalid index shall perform no operation."
- 11.5.1 L15748: "Both msb_expr and lsb_expr shall be constant integer
  expressions."

| Fixture | Checks |
| --- | --- |
| `unknown_constant_net_select` | Bit-selects `v[UNKNOWN]` of a variable (stays `xxxx`), `n[UNKNOWN]` beside `n[3] = 0` (`0zzz`), alone (`r=zzzz`) and with a function call on the right (`s=zzzz`; the call still runs: `calls=2` after `a` changes); indexed part-selects `p[UBASE +: 2]` and `q[UBASE -: 3]` with `UBASE = 3'b1z0` beside constant drivers (`zzzzzz01`, `1zzzzzzz`) and of a variable (`w` stays `x`); a concatenation part `{c[UNKNOWN], m}` (`c=zzz0`, `m` follows `a`), a packed dimension `d[UNKNOWN][1]` (`zzzzzzz1`) and a net-array element `e[UZ]` (`e0=zz0z e1=zzzz`); a read `q[UBASE +: 2]` gives `xx`. With `--vpi` too. |
| `neg_unknown_part_select_bound` | Nearest variant: `p[UBASE:1]` leaves the width undetermined and is rejected at the bound (`SLANG-ValueMustNotBeUnknown` at 8:14); the reference rejects it too. |

## 2. A constraint loop over an empty array (sanitizer finding)

The solver's expansion of a `foreach` constraint over an array with no
elements passed `items.data + base` with a null `items.data` when no loop had
pushed an item yet: an offset from a null pointer, undefined behavior that
Clang's UBSan reports (`applying zero offset to null pointer`). The result was
correct; the expansion now passes no pointer for no items.

- 18.5.7 L29836-29837: "Iterative constraints allow arrayed variables to be
  constrained using loop variables and indexing expressions, or by using
  array reduction methods."
- 18.5.7.2 L29939-29940: "In the context of a constraint, an array
  reduction method is treated as an expression iterated over each element of
  the array, joined by the relevant operand for each method." The sum of no
  elements is 0 (decision S30-D6).

| Fixture | Checks |
| --- | --- |
| `constraint_loop_over_empty_array` | Twenty randomizations with an empty queue `lim` and an empty dynamic array `dyn` under `foreach` constraints, and `t == lim.sum() with (int'(item))` (so `t` is 0): `empty: fails=0 bad=0`. Nearest variant: with two elements each, `v <= 3`, `v` differs from both `dyn` elements and `t == 8`: `filled: fails=0 bad=0`. Every value lane and both optimizer modes. |

## 3. Constant functions in replication counts and delays

`{$clog2(W){x}}` in a continuous assignment stopped with CODEGEN-001
("unsupported bound expression"), and a continuous assignment delay of a
constant function call was rejected as run-time valued: lowering evaluated
replication counts and delay values again with its own evaluator. Slang folds
replication counts when it binds them; delay values it does not fold, so the
capture folds each delay value of a timing control. Lowering reads those
values (`Db::folded_constant`). A delay of a variable stays a run-time delay.

- 11.2.1 L14150-14152: "The operands of a constant expression consist of
  constant numbers, strings, parameters, constant bit-selects and
  part-selects of parameters, constant function calls (see 13.4.3), and
  constant system function calls only."
- 11.4.12.1 L15266-15267: "a concatenation preceded by a non-negative, non-x
  and non-z constant expression, called a replication constant".
- 20.8.1 L34813: "The system function $clog2 shall return the ceiling of the
  log base 2 of the argument".
- 1364-2001 7.14.1 L7548-7550: "The syntax for delays on gate primitives
  [...], nets, and continuous assignments shall allow three values each for
  the rising, falling, and turn-off delays. The minimum, typical, and maximum
  values for each delay shall be specified as constant expressions".

| Fixture | Checks |
| --- | --- |
| `constant_functions_in_counts_and_delays` | Replication counts `$clog2(12)` (4), `$bits(byte_t)` (8), `$size(arr, 2)` (2), `$unpacked_dimensions(arr)` (2), a constant function `twice(2)` (4), `$countones(4'b1011)` (3) and `$high(arr) + $low(arr, 2) - 1` (3) in continuous assignments; procedural delays `#($clog2(W))`, `#($bits(byte_t))`, `#($size(arr))`, `#(twice(N))`, `#($countones(4'b0111))` and `#($clog2(W) * 2 + $increment(arr))` (times 5, 13, 17, 27, 30, 39) and a variable delay `#(dyn)` (42); continuous assignment delays `#($clog2(W))` (4), `#(twice(3))` (6) and `#($rtoi(2.7))` (2) after `x` falls at 42. With `--vpi` too. |
| `constant_function_delay_v2001` | Nearest variant, Verilog-2001: `assign #(double(P))` and `buf #(double(P) + 1)` with a constant function: `y` rises at 14 and `z` at 15 after `x` rises at 10. |

## 4. Processes writing disjoint elements are one driver each (LINT-005)

`multi-driver` counted a process as a driver of its whole target signal, so
the `always_ff` blocks of a generate loop that each write `q[g]` were
reported (515 of 570 warnings on one user design's 38 testbenches). A process
now drives the longest static prefixes of its targets, as continuous
assignments already did; prefixes that share a bit, or a run-time index, are
still two drivers.

- 6.5 L4657-4659: "it shall be an error to have multiple continuous
  assignments or a mixture of procedural and continuous assignments writing
  to any term in the expansion of a written longest static prefix of a
  variable".
- 9.2.2.2 L11214-11215: "Variables on the left-hand side of assignments
  within an always_comb procedure, including variables from the contents of
  a called function, shall not be written to by any other processes".
- 11.5.3 L15909-15910: "Informally, the longest static prefix of a select is
  the longest part of the select for which an analysis tool has known values
  following elaboration."

| Fixture | Checks |
| --- | --- |
| `per_genvar_process_drivers` | `always_comb q[0]` and one `always_ff` per genvar writing `q[g]`, one `always_ff` per genvar writing `r[g][0]` and `r[g][1]`, and two `always_ff` writing `p[3:0]` and `p[7:4]`: no LINT-005, and the values the reference prints. |
| `overlapping_process_drivers` | Nearest variant: two processes writing `s[1]`, one writing `t[i]` with a run-time `i` beside one writing `t[3]`, and `u[5:2]` against `u[3:0]`: one LINT-005 each for `s`, `t` and `u` (2 drivers), and the values the reference prints. |

## 5. Signed pattern bindings in the column layout

simb-narrow fixed signed pattern bindings of packed aggregates. An aggregate
beyond packed capacity keeps one column per member (here a record with
4097-element member arrays and a tagged union with a 131,072-element member);
its bindings already had the type of their position, signed for a signed
member and for a signed element of an unpacked array member, in both
optimizer modes and with `--vpi`. No change; the case pins it.

The reference rejects these `matches` forms (pattern matching of unpacked
aggregates is not implemented there), so `signed_column_bindings.out` is
derived from the text: each line prints values, comparisons with 0, a
sign-extending assignment to a `longint` and an arithmetic shift, which
differ between a signed and an unsigned binding.

- 12.6 L17779-17780: "Each pattern identifier is implicitly declared as a
  new variable within the pattern's scope, with the unique type that it shall
  have based on its position in the pattern."
- 12.6 L17788-17789: "If the match succeeds, the pattern identifiers are
  bound to the corresponding members from V, using ordinary procedural
  assignment."

| Fixture | Checks |
| --- | --- |
| `signed_column_bindings` | Members `cnt` (`bit signed [3:0]`, -2), `dl` (`logic signed [5:0]`, -5) and unsigned `st` (12): `lt=110`, `ext=-2`, `-2 >>> 1 = -1`, `-5 >>> 1 = -3`; a packed member's signed field (-3) and unsigned field (9); `byte` elements of a 4-element and a 4097-element member array (-1, -3, -7, 5); nested packed and unpacked patterns, a whole-value binding, a `case ... matches` guard (`-2 + -5 = -7`), an automatic function's bindings (`-2 + -3 = -5`) and a tagged member (`-100`). With `--vpi` too. |
