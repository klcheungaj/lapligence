# simb-defects-6: differences from an industry-standard simulator

Reduced cases, one group per item. Every `.out` file but the one of
section 7 is the output of an industry-standard simulator on the same
source; the negative cases are
rejected there too unless their section says otherwise. The sources run
through the public CLI in both optimizer modes
([suite](../../../../sim_feature_completion/ki_simb_defects_6.rs)). Line
numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

## 1. `foreach` over an element of a nested container

`foreach (aq[5][i])` over `logic [7:0] aq[int][$]` walked the keys of `aq`
instead of the elements of `aq[5]`: the loop took the variable the frontend
resolves the array to and ignored the select. The same happened for every
element selected by integral indices (fixed, queue and dynamic levels, and
selects that cross an associative level such as `aaq[1][4]`). The loop now
iterates the element the select names: queue and dynamic levels count to the
element's size at every test, an associative level walks the keys of the
nested array, a missing outer key gives no iteration and creates nothing.
`foreach_nested_elements.sv` covers associative, queue, dynamic and fixed
outer levels, multidimensional fixed views, record and fixed-element members,
string keys, class properties, `ref` formals, automatic locals, packed
element bits, 65-bit elements and string elements.

The 2009 text names only an identifier as the loop's array; the element
select form is an extension (the frontend warns `-Wnonstandard-foreach`)
that llg and the other simulator accept with the same meaning. Changing the
array's size inside the loop is undefined, so the cases do not.

Two forms stop with a located error: a fixed level holding containers
(`foreach (af[3][j, i])` over `int af[int][2][$]`,
`foreach_element_fixed_level.sv`; the other simulator iterates it, and a
run-time index below a fixed element is a known llg limit), and a selection
that calls a function (`foreach (aq[next()][i])`,
`foreach_element_call_index.sv`), which every bound test would call again.

- 12.7.3 L18183-18184: "The foreach-loop construct specifies iteration over
  the elements of an array. Its argument is an identifier that designates any
  type of array followed by a comma-separated list of loop variables enclosed
  in square brackets."
- 12.7.3 L18231-18232: "If the dimensions of a dynamically sized array are
  changed while iterating over a foreach-loop construct, the results are
  undefined and may cause invalid index values to be generated."

## 2. An untyped assignment pattern as a `default` value

`a = '{default: '{4'h7, 4'h1, 4'h2, 4'h3}}` on `quad_t a[3]` was accepted:
the frontend binds such a pattern to each packed leaf (here to the bits of
each `logic [3:0]`), so it gave wrong values. A default correspondence is not
an assignment-like context and an untyped pattern needs one, so llg now
rejects it with `SLANG-PatternUntypedDefault` at the value
(`untyped_default_pattern.sv`), as the other simulator does. A typed pattern
(`quad_t'{...}`) has a self-determined type and stays legal
(`typed_default_patterns.sv`).

- 10.8 L13533-13537: "No other contexts shall be considered assignment-like
  contexts. In particular, none of the following shall be considered
  assignment-like contexts: [...] A default correspondence between an
  expression in an assignment pattern and a field or element in a data object
  or data value"
- 10.9 L13549-13551: "An assignment pattern has no self-determined data type,
  but can be used as one of the sides in an assignment-like context (see 10.8)
  when the other side has a self-determined data type."
- 10.9 L13608-13610: "Unlike an assignment pattern, an assignment pattern
  expression has a self-determined data type and is not restricted to being
  one of the sides in an assignment-like context."

## 3. A whole-array pattern keeps an associative array's default

`a = '{1: 10}` after `a = '{default: 7}` reset the default: a read of a
missing key gave 0. Every whole-array pattern lowered to "delete the entries,
reset the default, set the new default if any". The default now changes only
when the pattern has a `default:` key, as in the other simulator: for packed,
65-bit, real and string elements, nested queue and associative elements,
nested elements as targets, class properties and record members
(`assoc_pattern_keeps_default.sv`). A nested pattern builds the new array
apart and copies the old default into it (`CopyDefault`) only after its
elements, which are new values of their own: `na = '{1: '{2: 20}}` gives
`na[1]` no default. `delete()` and a copy of another array (`a = b`, which
takes `b`'s default or its absence) behave as before. A nonblocking
assignment of a whole associative array, which the other simulator does not
accept, keeps the default the same way.

- 7.9.11 L8954-8956: "Associative array literals use the '{index:value}
  syntax with an optional default index. Like all other arrays, an
  associative array can be written one entry at a time, or the whole array
  contents can be replaced using an array literal."
- 7.9.11 L8967-8968: "If a default value is specified, then reading a
  nonexistent element shall yield the specified default value, and no warning
  shall be issued."
- 7.9.11 L8970: "Defining a default value shall not affect the operation of
  the associative array methods (see 7.9)."

The text does not say whether a literal without a default index replaces the
default; llg follows the other simulator.

## 4. Nested writes create the levels they pass through

`dq[9][0] = 8'h5` on `logic [7:0] dq[int][$]` without an entry at 9 wrote
nothing: the nested write paths stopped at the missing key, and at any queue
level whose index was its size. A write through a missing key now creates the
entry from the array's default (its `default:` value, or the element's
initial value), and a queue level at any depth, the array's own included,
takes a write at its size as an append of an element with its initial value,
for whole element, packed, real, string, record member and nested writes
(`nested_write_creates.sv`, `queue_write_creates.sv`). The entry is created
even when the rest of the path then selects nothing (`dqd[4][7]`, `dd[3][0]`
on an empty dynamic element), as in the other simulator. A dynamic level
takes no new element. An index past a queue's size is ignored with the
invalid-write warning; the other simulator stops the run at such an index of
a record member's queue or of an outer dynamic level, so the cases use one
only where it does not.

- 7.10.1 L9044-9047: "An invalid index (i.e., a 4-state expression with X's or
  Z's, or a value that lies outside 0...$+1) shall cause a write operation to
  be ignored and a run-time warning to be issued; however, writing to
  Q[$+1] is legal."
- 7.8.6 L8722-8723: "If an invalid index (i.e., 4-state expression has X's) is
  used during a read operation or an attempt is made to read a nonexistent
  entry, then a warning shall be issued"

## 5. `%p` of a wide row of a descriptor array

`pattern_cells.sv`: `%p` of a row of a descriptor array (`w[1]`), of the whole
array (`dn`) or of a sub-array (`g[1]`) wider than a packed value (2^20 bits)
was rejected ("its storage cannot be read as one value here"): the pattern
walker read only a packed image. Such a value now prints from the array's
cells in place (`IrPatternSource::Cells`), unwritten cells unmaterialized,
with an invalid row index printing the default cell. The elements are signed
vectors, enums and packed structures of signed members, which both
simulators print alike; the other simulator prints unsigned elements as
`'h` values and integral associative keys as `0x` values, which llg does
not follow (decision S24-D2, see the report). Narrower values keep their
packed path.

- 21.2.1.7 L36387-36388: "The %p format specifier may be used to print
  aggregate expressions such as unpacked structures, arrays, and unions."
- 21.2.1.7 L36415: "All other singular data types shall print their values as
  they would unformatted."

## 6. `$asserton` after a tick in the same time step

`asserton_after_tick.sv`: `$asserton` that runs in the Active region after a
leading clock tick, before that step's Observed region, lets the tick begin
an attempt, as the other simulator does; llg dropped the edge, which reached
only assertions that were on when the clock changed. `$assertkill` then
`$asserton` keeps the attempt the tick begins (`a_kill`: the kill finds no
attempt of this tick yet, since attempts begin in Observed). The edge counts
once after `$assertoff; $asserton` (`a_offon`), on a negedge clock (`a_neg`),
for a sequence and a repetition (`a_seq`, `a_rep`) and with a pass action
(`a_pass`); `$asserton` one time unit later (`a_late`) or from a program's
Reactive code after the Observed region (`a_prog`) leaves the tick alone.
The default run evaluates the predicate assertions in a compiled batch and
`--no-opt` in the generic evaluator; both take the edge. A clock with an
`iff` gate takes no such edge: its condition at the edge is not kept (see
the report).

- 4.4.2.5 L3168-3169: "The Observed region is for evaluation of property
  expressions when they are triggered. During property evaluation, pass/fail
  code shall be scheduled in the Reactive region of the current time slot."
- 20.12 L35048: "$assertoff shall stop the checking of all specified
  assertions until a subsequent $asserton."
- 20.12 L35054-35055: "$assertkill shall abort execution of any currently
  executing specified assertions and then stop the checking of all specified
  assertions until a subsequent $asserton."
- 20.12 L35058: "$asserton shall reenable the execution of all specified
  assertions."

## 7. A null pass statement is no action

`null_pass_statement.sv`: `assert property (p);` and `cover property (p);`
have a null pass statement. It made a pass action process, spawned on every
pass, and kept the assertion out of the compiled batches. Now it is no action,
as a missing one is (and as VPI already reported it, A17-D4): the two
asserts are batch members and the cover registers no pass action (the test
reads the generated model). A null fail statement (`else ;`) still replaces
the default `$error`. The output, with `$assertpassoff`, `$assertpasson` and
`$assertfailoff` on the assertion with an explicit pass action, is what it
was. The other simulator does not accept the action control tasks in its
SystemVerilog 2009 mode, so the `.out` follows the 20.12 text; it is also
llg's output before the change.

- 16.15.1 L26455-26456: "When no action is needed, a null statement (i.e., ; )
  is specified. If no statement is specified for else, then $error is used as
  the statement when the assertion fails."
- 20.12 L35116-35117: "$assertpassoff shall stop execution of the pass action
  for vacuous and nonvacuous success of all the specified assertions."
