# KI dynamic select prefix

A constant part-select, indexed part-select, bit-select or member below a
runtime selector (`v[i][7:0]`, `m[1][j][3:0]`, `ps[i].lo[3:0]`, the bit of
an instance-array terminal `e[k +: 2]` that one instance gets) reads, and
writes, the longest static prefix that encloses the runtime selector: all of
`v`, the row `m[1]`, all of `ps`. A reader must wake on a change of any bit
of that prefix, and a writer covers its whole expansion. Before this fix the
constant select was placed inside the enclosing prefix as if the runtime
selector named element 0, with its bit positions scaled by the element
count: `v[i][7:0]` of a `logic [3:0][159:0] v` waited on bits 0 to 159 only,
so a change of `v[1][7:0]` with `i = 1` never re-evaluated the reader. The
suite is `tests/sim_feature_completion/ki_dynamic_select_prefix.rs`; every
fixture has top `tb` and a `` `timescale 1ns / 1ps `` directive. The `.out`
files and the diagnostics below are derived by hand from the clauses; `llg`
with this fix and the industry-standard simulator print the same `.out` text.

## Clauses

IEEE 1800-2009, `SystemVerilog-1800-2009.txt`:

- 11.5.3 L15909-15911: "Informally, the longest static prefix of a select is
  the longest part of the select for which an analysis tool has known values
  following elaboration. This concept is used when describing implicit
  sensitivity lists (see 9.2.2.2) and when describing error conditions for
  drivers of logic ports (see 6.5)."
- 11.5.3 L15927-15928: "An indexing select is a static prefix if the
  indexing select prefix is a static prefix and the select expression is a
  constant expression."
- 11.5.3 L15944-15948: "m[1][i] // longest static prefix is m[1]",
  "m[p][1] // longest static prefix is m[p][1]",
  "m[i][1] // longest static prefix is m".
- 10.3.2 L12819-12821: "whenever an operand in the right-hand expression
  changes value, the whole right-hand side shall be evaluated. If the new
  value is different from the previous value, then the new value shall be
  assigned to the left-hand side."
- 9.2.2.2.1 L11184-11185: "The implicit sensitivity list of an always_comb
  includes the expansions of the longest static prefix of each variable or
  select expression that is read within the block".
- 9.4.2.2 L11892-11893: "The implicit event_expression, @*, is a convenient
  shorthand that eliminates these problems by adding all nets and variables
  that are read by the statement".
- 9.4.2 L11807-11809: "An implicit event shall be detected on any change in
  the value of the expression. [...] A change of value in any operand of the
  expression without a change in the result of the expression shall not be
  detected as an event."
- 23.3.3.5 L41555-41557: "If the port connection is a packed array, each
  instance shall get a part-select of the port connection, starting with all
  right-hand indices to match the rightmost part-select and iterating through
  the rightmost dimension first."
- 6.5 L4657-4659: "it shall be an error to have multiple continuous
  assignments or a mixture of procedural and continuous assignments writing
  to any term in the expansion of a written longest static prefix of a
  variable".

## `dynamic_select_reads`

The selectors hold `i = 3`, `k = 0`, `j = 3`, `r = 0` until t8. At time 1
the process writes `v = {0123, 4567, 89ab, cdef}` (so `v[3] = 0123` down to
`v[0] = cdef`) and clears `m` and `ps`; every reader then holds its value at
t1. Each later step changes one element and nothing else, so only a reader
whose prefix covers that element may change. `events` counts the event
control `@(v[i][7:0])` from t1 on.

- t1: `lo = v[3][7:0] = 23`, `hi = v[0][15:8] = cd`, `up = v[3][7:4] = 2`,
  `dn = v[0][11:8] = d`, `row = m[1][3][3:0] = 0`, `col = m[0][1][7:4] = 0`,
  `mem = ps[3].lo[3:0] = 0`, `bit = v[3][9]` (`0123`: bit 9 is `0`),
  `fixed = v[2][7:0] = 67`, `comb = 23`, `star = cd`, `events = 0`.
- t2: `v[3] = a6c3`: `lo = c3`, `up = c`, `bit = 1` (bits 11:8 are `6`),
  `comb = c3`, and the event control sees `23` become `c3`: `events = 1`.
- t3: `v[0] = 5a00`: `hi = 5a`, `dn = a`, `star = 5a`.
- t4: `m[1][3] = 96`: `row = 6` (prefix `m[1]`, 11.5.3 `m[1][i]`).
- t5: `m[0][1] = 7e`: `col = 7` (prefix `m`, 11.5.3 `m[i][1]`).
- t6: `ps[3] = 1234`: `mem = 4` (`ps[3].lo = 34`).
- t7: `v[2] = 00ff`: only `fixed`, whose prefix is the constant `v[2][7:0]`,
  changes to `ff`; the selected elements keep their values, and no reader of
  `v[3][7:0]` sees a change in its result, so `events` stays `1` (9.4.2).
- t8: `i = 2`: `lo = v[2][7:0] = ff`, `up = f`, `bit = 0`,
  `mem = ps[2].lo[3:0] = 0`, `comb = ff`; `c3` becomes `ff`: `events = 2`.

`fixed` and `bit` are the nearest legal forms that worked before: a
constant select of a constant element keeps its exact bits, and `v[i][9]` is
one multidimensional select whose runtime first index already bounded it by
`v`. The test runs the fixture in default, `--no-opt` and `--vpi` mode.

## `instance_array_terminals`

The selectors hold `k = 5` and `j = 2`, which t1 prints. Each instance of
`ue[1:0]` gets one bit of `e[k +: 2] = e[6:5]` (23.3.3.5): `ue[0]` the right
bit `e[5]`, `ue[1]` the left bit `e[6]`. Each instance of `up[1:0]` gets one
bit of `pv[2][1:0]`, inverted by the `2'b11` operand.

- t1: everything is zero: `w = 00`, `x = 11`.
- t2: `e[5] = 1`: `w = 01`.
- t3: `e[6] = 1`: `w = 11`.
- t4: `pv[2] = 0001`: `x = 01 ^ 11 = 10`.
- t5: `pv[0] = 1111` lies outside `pv[2]`: nothing changes.

Before this fix `ue[0]` waited on `e[4:1]` and `ue[1]` on `e[8:5]`, so `w`
stayed `00` at t2 and read `10` from t3 on. `x` waited on all of `pv` before
too and pins that form. The test runs the fixture in default and `--no-opt`
mode.

## Negatives

Each stops compilation with one located `CODEGEN-002` error:

| Fixture | Location | Error |
| --- | --- | --- |
| `neg_continuous_select_writers` | 16:10 | multiple continuous assignments to variable storage `tb.cv (packed bits 28 +: 4)`: the output port connected to `cv[i][3:0]` writes the prefix `cv`, so `assign cv[3][7:4]` writes a term of its expansion |
| `neg_mixed_select_writers` | 12:10 | `cv` written by `always_comb cv[i][3:0] = a` and by `assign cv[3][7:4] = b` |

Before this fix both ran, because the runtime-select write was keyed to bits
0 to 15 of `cv` and did not overlap bits 28 to 31. `neg_continuous_select_writers`
wrote `cv[i][3:0]` by a continuous assignment, which is rejected at the target
since decision SB-D2 (Table 10-1), so it now writes it through an output port,
an implied continuous assignment that `llg` keeps (A19-D95). The
industry-standard simulator rejects that connection at the target already,
and it runs `neg_mixed_select_writers` without the 6.5 error, which it does
report for the constant-select form `always_comb cv[3][7:4] = a`. `llg`
follows the text for both.
