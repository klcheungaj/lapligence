# simb-defects-7: nested container elements and `$asserton` on gated clocks

Reduced cases of the simb-defects-7 items, run by
`tests/sim_feature_completion/ki_simb_defects_7.rs`. Every `.out` is the
output of an industry-standard simulator for the fixture of the same name;
`asserton_vpi.out` is that of `asserton_gated_clock.sv`, whose `$asserton`
calls `asserton_vpi.c` replaces by `vpi_control(vpiAssertionEnable)` at the
same moments. Each test fails before its item's change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

## 1. Patterns of queues of queues of records (`nested_record_patterns`)

`rq = '{'{'{8'h3, 4}}}` on `rec_t rq[$][$]` stopped with "container element
has no type descriptor": the temporary that builds each inner queue had no
record descriptor. It now takes the descriptor of the level it stands for.
The fixture covers whole, element and inner patterns, `push_back` and
`push_front` of a pattern, dynamic and associative outer levels, three levels
and a record with string and 66-bit members.

10.9 (L13549-13550): "An assignment pattern has no self-determined data type,
but can be used as one of the sides in an assignment-like context (see 10.8)
when the other side has a self-determined data type."

10.9.1 (L13645-13647): "The expressions shall match element for element, and
the braces shall match the array dimensions. Each expression item shall be
evaluated in the context of an assignment to the type of the corresponding
element in the array."

## 2. Increments and compound assignments of nested elements (`nested_element_updates`)

`dq[10][0]++` and `dqd[11][0] += 1` were rejected. Statement and expression
forms now read the element, compute the value and write it back through the
nested write path, at any depth and for queue, dynamic and associative levels,
packed (also 66-bit) and real elements, a string-keyed outer level, a record
member, and a fixed outer level. The expression forms (`x = q[0][1]++`,
`x = (q[1][0] += 100)`) also cover one-level containers, which were rejected
too, and an associative array property of an object held in an associative
array (`v = ++t["a"].count["x"]`, `prefix_increment_object_member`, formerly
a located limit in `ki_audit`). Each index is evaluated for the read and again for the write, so an index
must be free of side effects (the statement form of a one-level element
already required that).

A missing key reads the default and the write creates the entry. Without a
user default llg reports the read of a nonexistent entry, as for a one-level
`aa[k]++` (five warnings in the fixture); the industry-standard simulator
prints none.

11.4.1 (L14479-14480): "An assignment operator is semantically equivalent to a
blocking assignment, with the exception that any left-hand index expression is
only evaluated once."

11.4.2 (L14496-14498): "SystemVerilog includes the C increment and decrement
assignment operators ++i, --i, i++, and i--. These do not need parentheses when
used in expressions. These increment and decrement assignment operators behave
as blocking assignments."

11.4.2 (L14510-14511): "The increment and decrement operators, when applied to
real operands, increment or decrement the operand by 1.0."

7.8.6 (L8722-8723, L8735-8736): "If an invalid index (i.e., 4-state expression
has X's) is used during a read operation or an attempt is made to read a
nonexistent entry, then a warning shall be issued; and the default initial
value for the array type shall be returned, as shown in Table 7-1. A user
specified default shall not issue a warning and returns the value specified in
7.9.11."

## 3. Byte selects of string elements (`string_element_bytes`)

`sa[2][i]` on `string sa[$]` was rejected, read and write; so were bytes of
elements of fixed arrays of strings (`fs[1][0]`, `f2[1][0][i]`) and of string
member arrays (`r.s[1][2]`, `r.s[i][0]`). A read is the string query of the
element. A write stores the byte in a copy of a container element and writes
the copy back, which creates a missing entry (`sd[9][0] = "a"`) and appends at
a queue level's size, as the industry-standard simulator does; a string with
storage of its own (a fixed array of strings, a record leaf) takes the byte in
place. A position past the end of the string and a zero byte change nothing.

6.16 (L5779-5781): "Str[index] Indexing. Returns a byte, the ASCII code at the
given index. Indices range from 0 to N-1, where N is the number of characters
in the string. If given an index out of range, returns 0."

7.10.1 (L9045-9047): "An invalid index (i.e., a 4-state expression with X's or
Z's, or a value that lies outside 0...$+1) shall cause a write operation to be
ignored and a run-time warning to be issued; however, writing to Q[$+1] is
legal."

## 4. Level mixes (`level_mixes`, `level_mix_strings`)

Every mix of fixed (F), dynamic (D), queue (Q) and associative (A) levels at
depth 2 and 3, one variable per mix: whole reads and writes with constant and
run-time indices, bit, part and indexed part selects (read and write),
increments and compound assignments, sizes, and the same for a string element
with byte reads and writes. Before the change 20 of the 80 integral mixes
failed: `new[]` of a dynamic level at depth 3 (`v[0][0] = new[2]`), every
access below an element of a multidimensional fixed array of containers
(`fq2[1][2][i]` on `int fq2[2][3][$]`, `v[2][2][$]`, `v[2][2][]`), and
`v[2][2][int]`, which overflowed llg's stack.

Nine mixes are left out: a fixed level inside a container element that holds
an associative array (`xFA`: "the element value has no nested associative
form"), and a run-time index at such a fixed level when it holds a queue or
dynamic array (`xFD`, `xFQ` with `v[k0][k1][k2]`); both are listed in
`docs/known_issues.md` ("Resizable containers at subroutine, object and
nesting boundaries" and "Unpacked records with string, real, chandle or
class-handle leaves").

`class_property_cell_bits`: a bit or part select of one element of a
multidimensional class property (`o.g[i][j][3]`) takes the same view path,
read and written; it was a located SIM-011 limit
(`sim_011/neg_multidim_property_cell_select`).
`staged_alias_unread`: a statement that names a nested associative element
only in a constant `$size` of a fixed level below it stages an alias it does
not read, and the generated C had an unused variable (`-Wall`), found by the
generated-C lint on `level_mixes`; the alias is now marked as read.

7.10.1 (L9024-9026): "Queues shall support the same operations that can be
performed on unpacked arrays. In addition, queues shall support the following
operations: A queue shall resize itself to accommodate any queue value that is
written to it".

7.4.5 (L8149): "In a list of dimensions, the rightmost one varies most
rapidly, as in C."

## 5. `$asserton` after a tick of a gated clock (`asserton_gated_clock`, `asserton_vpi`)

An edge skips an assertion that is off before its clock gate is evaluated, so
a later `$asserton` in that time step had no gate value for the tick and llg
left the tick unchecked. `$asserton`, and now also a VPI enable, evaluates the
gate when it turns the assertion on, with the values of that moment, and the
tick then begins an attempt as on an ungated clock. A gate that is closed at
the `$asserton` takes no attempt (`a_closed`); one opened between the edge and
the `$asserton` does (`a_opened`), as in the industry-standard simulator. A
sequence, a negedge clock and a later time step (no attempt) are covered.

4.4.2.5 (L3168): "The Observed region is for evaluation of property
expressions when they are triggered."

20.12 (L35058): "$asserton shall reenable the execution of all specified
assertions."

39.5.2 (L65908-65909): "vpiAssertionEnable enables starting new attempts for
this assertion. This has no effect on any existing attempts or if the
assertion is already enabled."

9.4.2.3 (L11987-11988): "The event expression only triggers if the expression
after the iff is true, in this case when enable is equal to 1. This type of
expression is evaluated when a changes and not when enable changes." For an
assertion that is off at the change, llg evaluates the expression at the
enable instead; the `a_opened` case shows that the industry-standard simulator
does the same.
