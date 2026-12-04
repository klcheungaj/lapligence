# simb-defects-4: real activation arrays, shared inline feeds, folded flags

Reduced cases, one group per defect. Every `.out` file is the output of an
industry-standard simulator on the same source, except
`inline_shortreal_locals.out` (section 3) and
`constant_functions_in_timing_flags.out` (section 4), which are derived from
the text. Positive sources run through the public CLI in both optimizer modes,
with and without `--vpi`
([suite](../../../../sim_feature_completion/ki_simb_defects_4.rs)). Line
numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

## 1. Real fixed arrays in processes and fork branches

`initial begin automatic real ra[3]; ... end` stopped with CODEGEN-003
(`fixed array has no width`), and a pattern initializer with CODEGEN-001: a
process's real-element array had no storage. Real, shortreal and realtime
arrays declared in a procedural block now use the activation storage a
function's real arrays use (automatic: initialized at each entry; static: a
model global initialized once before any process). A fork branch that names
an activation array of its parent (real or wider than one packed value)
borrows it in a fork-join and shares it in a fork-join_any or fork-join_none,
so the array lives as long as the last branch that names it; an input,
output or inout array formal that a detached branch names is copied into
that shared storage at entry and, for outputs, back at return.

Found on the way: the initializer of a static real array declared in a
function was dropped, so the array started at 0.0.

- 7.4 L8053: "Unpacked arrays can be made of any data type."
- 6.12 L5516-5518: "The shortreal data type is the same as a C float. The
  realtime declarations shall be treated synonymously with real declarations
  and can be used interchangeably."
- 6.21 L6896-6899: "Specific variables within a static task, function, or
  block can be explicitly declared as automatic. Such variables have the
  lifetime of the call or block and are initialized on each entry to the call
  or block"
- 6.21 L6941-6944: "an explicit static keyword shall be required when an
  initialization value is specified as part of a static variable's
  declaration to indicate the user's intent of executing that initialization
  only once at the beginning of simulation."
- 6.21 L6908-6909: "The lifetime of a fork-join block (see 9.3.2) shall
  encompass the execution of all processes spawned by the block. The lifetime
  of a scope enclosing any fork-join block includes the lifetime of the
  fork-join block."
- 9.3.2 L11430-11432: "join_none The parent process continues to execute
  concurrently with all the processes spawned by the fork. The spawned
  processes do not start executing until the parent thread executes a
  blocking statement."
- 9.3.2 L11482-11484: "Within a fork-join_any or fork-join_none block, it
  shall be illegal to refer to formal arguments passed by reference other
  than in the initialization value expressions of variables declared in a
  block_item_declaration of the fork."
- 13.3 L18474-18476: "input // copy value in at beginning / output // copy
  value out at end / inout // copy in at beginning and out at end"
- 20.7 L34710-34711: "$size shall return the number of elements in the
  dimension, which is equivalent to $high – $low + 1."
- 10.9.1 L13645-13646: "The expressions shall match element for element, and
  the braces shall match the array dimensions."

| Fixture | Checks |
| --- | --- |
| `process_real_arrays` | A static `real total[2]` of a `forever` block keeps its value across iterations; automatic `real`, `shortreal [2][3]` and `realtime` arrays of an `initial` block and of a task, with element and pattern writes, reads, `foreach` and `$size`; an automatic array in a loop body is initialized at each entry. |
| `static_real_array_initializers` | Found defect: `static real sa[3] = '{1.0, 2.0, 3.0}` in a function and in a block start at their initializer and keep their values between calls (`12`, `22`, not `10`, `20`). |
| `neg_real_array_pattern_count` | Nearest illegal form: `automatic real ra[3] = '{1.0, 2.0}` (`SLANG-WrongNumberAssignmentPatterns` at 6:28). |
| `fork_real_arrays` | A join_none branch of a task reads its real and shortreal arrays after the task returned; a join_any branch writes the parent's array after the parent resumed; nested fork-join branches with `foreach` and `$size`; an input real array formal read by a fork-join branch; a branch-local array beside a parent array the parent writes after a join_none. |
| `fork_descriptor_arrays` | The same for `logic [31:0] wide[40000]` (descriptor storage) in a process and a task, join_none and fork-join. |
| `fork_array_formals` | Input, output and inout real and descriptor array formals named by join_none branches: each branch sees its activation's values after the call; an output or inout reaches the actual at return, before the branch runs. |
| `neg_ref_array_formal_join_none` | Nearest illegal form: a join_none branch naming a `ref` array formal (`CODEGEN-002` at 7:7). |

## 2. Instance copies share inline randomize feeds

Each instance of a module body with an inline-constraint `randomize() with`
got its own feed function (and with it its own copy of the calling task), so
the model grew by about 361 C lines per instance. The feed now carries no
instance in its identity: its statics, its problem and its site are operands
of the shared body, as for plain feeds. Model lines for 1, 5 and 50 copies of
a module calling one inline randomize: 1397, 2883, 19094 before; 1397, 1770,
5111 after (about 76 lines per further instance, the per-instance problem
tables). The unit test
`feed_tests::module_instances_share_one_inline_feed_body` pins the count.

- 18.7 L30493-30494: "By using the randomize() with construct, users can
  declare in-line constraints at the point where the randomize() method is
  called. These additional constraints are applied along with the object
  constraints."

| Fixture | Checks |
| --- | --- |
| `shared_inline_feeds` | Ten copies of one module (six direct, four in a generate loop with a parameter) each randomize with constraints reading their own instance's static, a parameter copy and the caller's automatic, at their own time; each prints its own solution. |

## 3. Two-state and shortreal locals in inline constraints

A borrowed binding of an inline constraint does not carry the caller's
two-state or shortreal flag. The values the solver reads are the same, so no
value differs and nothing changed; these cases pin it.

- 6.11.2 L5489-5490: "When a 4-state value is automatically converted to a
  2-state value, any unknown or high-impedance bits shall be converted to
  zeros."
- 11.8.1 L16207-16208: "If any operand is real, the result is real. If any
  operand is unsigned, the result is unsigned, regardless of the operator."
  (A negative `byte` is cast to `int` before it is compared with an unsigned
  `bit [7:0]`.)
- 6.12 L5516: "The shortreal data type is the same as a C float."
- 6.12.2 L5531-5533: "Real numbers shall be converted to integers by
  rounding the real number to the nearest integer, rather than by truncating
  it. [...] If the fractional part of the real number is exactly 0.5, it
  shall be rounded away from zero."
- 20.5 L34480-34481: "$shortrealtobits converts values from a shortreal type
  to the 32-bit vector representation of the real number."

| Fixture | Checks |
| --- | --- |
| `inline_two_state_locals` | `bit [3:0]` assigned `4'bx1x1` (stored `0101`: `a=5`), `int`, `longint`, `byte`, `shortint` and `bit [1:0]` locals of a process, a function (input and `ref` formals) and a task's fork branch, signed and unsigned. |
| `inline_shortreal_locals` | Derived from the text (the reference does not accept real operands in constraints): `shortreal s = 16777217.0` holds 16777216.0, so `int'(s) - 16777200` is 16 (a real would give 17); `$shortrealtobits` of `16777216.0` (`4b800000`) and `0.5` (`3f000000`) less `4b7fffe0` and `3effffd0` give 32 and 48; a function's input shortreal formal gives the same; a task local `2.75` gives `int'(ts) = 3` (rounded, 6.12.2) and `402fffd0` less than `40300000` by 48. |

## 4. Constant system functions in initializers, drivers and timing-check flags

The flags of `$timeskew` and `$fullskew` are constant expressions, which may
call constant system functions; codegen evaluated them itself and rejected
any call (CODEGEN-001). It now reads the value the frontend folded, as for
the limits; only a literal flag, whose node holds its value, is read
directly. Variable initializers, net declaration assignments and continuous
assignments are no constant contexts: their right-hand side runs as written
(a user function in them runs and prints), and constant system calls in them
already lowered to their values.

Found on the way: a static unpacked structure with a real member whose
pattern called a function stopped with CODEGEN-006 (`function has no C
name`): the pattern was lowered before any subroutine had a prototype. It
now runs at the declaration's slot of the static schedule, as a scalar
initializer with a call does.

- 31.4.2 L51497-51501: "event_based_flag (optional) Constant expression /
  remain_active_flag (optional) Constant expression"
- 31.4.2 L51519-51520: "It behaves like the $skew check when both the
  event_based_flag and the remain_active_flag are set."
- 11.2.1 L14151-14152: "The operands of a constant expression consist of
  constant numbers, strings, parameters, constant bit-selects and
  part-selects of parameters, constant function calls (see 13.4.3), and
  constant system function calls only."
- 11.2.1 L14160-14161: "Specifically, these are the conversion system
  functions listed in 20.5 and the mathematical system functions listed in
  20.8."
- 6.8 L5292: "Initial values are not constrained to simple constants; they
  can include run-time expressions"
- 6.8 L5286-5287: "Setting the initial value of a static variable as part of
  the variable declaration (including static class members) shall occur
  before any initial or always procedures are started"
- 10.3.1 L12791-12792: "The net declaration assignment, allows a continuous
  assignment to be placed on a net in the same statement that declares the
  net."

| Fixture | Checks |
| --- | --- |
| `constant_functions_in_initializers` | `$clog2`, `$bits`, `$size`, `$left`, `$right`, `$high`, `$countones` and `$rtoi` in variable initializers, a real initializer, net declaration assignments, constant continuous assignments and a process's automatic initializer; a user function with a `$display` in the same positions runs once each. |
| `constant_functions_in_timing_flags` | Derived from the text (the reference does not accept `$timeskew` or `$fullskew`): the Figure 31-1 waveforms of `adv_010/skew.v` with flags `$clog2(1), $rtoi(0.75)` (both off: one violation at 150), `$clog2(2), $countones(4'b0100)` (both on: seven, the last at 240), and `$fullskew` flags `$bits(1'b1), $size(arr) - 4` (event-based: 300) and `$left(arr) - 2, $rtoi(1.5)` (remain-active: 270); the same counts as `adv_010`'s literal flags. Run with `--no-timing-check-messages`. |
| `record_initializer_calls` | Found defect: `us_t us = '{a: dbl(2), r: 1.25, s: "one"}` with `dbl` printing, a later declaration reading it, a package structure calling a package function and a generate-block structure calling it. |

## 5. Frontend: an indexed part-select with an x/z constant base

The Slang patch line from simb-defects-3 (an x/z constant base of an indexed
part-select is a warning, not an error) is pinned by the frontend unit test
`an_indexed_part_select_with_an_unknown_constant_base_is_a_warning` in
`src/core/db/database/capture.rs`; the run-time behavior is section 1 of
`ki_simb_defects_3`.
