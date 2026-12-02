# simb-defects-1: defects found while fixing a user design

Reduced cases of defects found on the way, one group per defect. Every
`.out` file is the output of an industry-standard simulator on the same
source; the negative sources are rejected there too. Positive sources run
through the public CLI in both optimizer modes and with `--vpi`
([suite](../../../../sim_feature_completion/ki_simb_defects.rs)). Line
numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

## 1. Constant selects of members of unpacked-array cells

A member of an unpacked record that is an element of a member array
(`s.in[1].a`) lives inside that element's cell of the record's storage. A
constant select of it (`s.in[1].a[3:0]`) waited on the bits of the select
scaled into the whole cell, not the member's bits, so a write of
`s.in[1].a[3:0]` did not wake `ra`, and disjoint member writers were reported
as overlapping. Now each select reads and writes exactly its bits inside the
cell.

- 11.5.3 L15926-15928: "A field select is a static prefix if the field select
  prefix is a static prefix." and "An indexing select is a static prefix if
  the indexing select prefix is a static prefix and the select expression is
  a constant expression."
- 9.2.2.2.1 L11184-11185: "The implicit sensitivity list of an always_comb
  includes the expansions of the longest static prefix of each variable or
  select expression that is read within the block".
- 10.3.2 L12819-12820: "whenever an operand in the right-hand expression
  changes value, the whole right-hand side shall be evaluated."
- 6.5 L4653-4655: "a structure or array can have one element assigned
  procedurally and another element assigned continuously. And, elements of a
  structure or array can be assigned with multiple continuous assignments,
  provided that each element is covered by no more than a single continuous
  assignment."; L4657-4659: "it shall be an error to have multiple continuous
  assignments or a mixture of procedural and continuous assignments writing
  to any term in the expansion of a written longest static prefix of a
  variable".

| Fixture | Checks |
| --- | --- |
| `member_select_in_cell_reads` | Part, bit, indexed and whole-member reads of `s.in[k]` members, a nested `t.o[1].in[2].b[5:2]`, a packed member `u.fin[1].pk.lo` and its part `u.fin[2].pk.hi[3:2]`, the record array `arr[1].a[3:0]`, `always_comb` and `always @*`. Each step writes one select and only its readers change: step 2 gives `ra=9` (`rw=09`), step 3 `rb=7`, step 4 `rw=59 ca=5`, step 5 `rbit=1`, step 6 `rip=11`, step 7 `rt=a`, step 8 `rpk=6 rhi=10`, step 9 `rarr=c`, step 10 `star=e`; step 11 writes bits nobody reads. |
| `member_select_in_cell_writers` | Continuous assignments to `s.in[1].a[3:0]`, `s.in[1].b[3:0]`, `s.in[1].b[7:4]`, `s.in[2].a[6]` and two bits of `t.o[0].in[3].b`, and a procedural write of `s.in[1].a[7:4]`: all legal. `54 1f Xx 01`, then `56 e2 Xx 10`. |
| `neg_member_select_in_cell_writers` | `s.in[1].a[3:0]` and `s.in[1].a[5:2]` share bits 3:2: CODEGEN-002 at 12:10 naming `tb.s.in__i1[8 +: 4]`. |

## 2. Unpacked records written member by member are driven

Lint (LINT-017) reported a record as read without a driver when every write
went through an element select of a member array or of a record array
(`sp.in[1].a[3:0]`, `rq[2].a[7:4]`). Such a write now drives its record. The
fixture runs with `-Werror`, so any lint warning fails it.

- 6.5 L4653-4654: "a structure or array can have one element assigned
  procedurally and another element assigned continuously."

| Fixture | Checks |
| --- | --- |
| `record_member_writes_drive_record` | Procedural writes of `sp.in[1]` members and `rq[2].a[7:4]`, continuous writes of `sc.in[0]` members and `tn.o[1].in[2].a[7:4]`: `x9 12 xc 3c 3x 7x` and no lint report. |

## 3. Selectors and operands of port actuals are read

Lint (LINT-001) reported a signal as never used when only a port actual read
it: the selector of an instance-array terminal (`e[k +: 2]`), the selector of
a single instance's terminal (`e[j]`) and the operands of an expression
actual (`p & q`). The fixture runs with `-Werror`.

- 23.3.3 L41452-41453: "Each port connection shall be a continuous assignment
  of source to sink, where one connected item shall be a signal source and
  the other shall be a signal sink."
- 28.3.6 L46941-46942: "If bit lengths are different, each instance shall get
  a part-select of the port expression, of a bit length equal to the instance
  port bit length."

| Fixture | Checks |
| --- | --- |
| `port_actual_selectors_used` | `u[1:0]` takes `e[2:1] = 11`, `g` takes `e[2] = 1`, `z` takes `p & q = 1`: `11 1 1` and no lint report. |

## 4. Writer names in driver conflicts

A conflict named a continuous assignment, a gate or a port by an invented
hierarchical name (`tb.continuous`, `tb.gate`, `tb.d2.port`). Sites without
a name of their own are now named by their kind and scope, as everywhere
else: ``continuous assignment in `tb.u` ``, ``gate in `tb` ``, ``port
`tb.d2.y` ``.

- 6.5 L4657-4659 (quoted under 1); 10.3.2 L12824-12826: "Variables can only
  be driven by one continuous assignment or by one primitive output or module
  output. It shall be an error for a variable driven by a continuous
  assignment or output to have an initializer in the declaration or any
  procedural assignment."

| Fixture | Location | Error |
| --- | --- | --- |
| `neg_site_name_continuous` | 7:10 | multiple continuous assignments to `tb.u.v[0 +: 4]`, also written by continuous assignment in `tb.u` at 8:10 |
| `neg_site_name_gate` | 10:3 | process `tb.always_comb` has multiple writers for `tb.g`, also written by gate in `tb` at 9:7 |
| `neg_site_name_port` | 4:32 | multiple continuous assignments to `tb.v[0 +: 4]`, also written by port `tb.d2.y` |

## 5. Disable conditions read current values in the Observed region

The disable condition was tested when the clock edge started an attempt, in
the Active region, so a reset released by a nonblocking assignment at that
edge still disabled the attempt. It is now tested when the attempt is
evaluated in the Observed region, with current values (decision SB-D1).

- 16.13 L24470-24471: "The values of variables used in the disable condition
  are those in the current simulation cycle, i.e., not sampled."
- 16.6 L21561: "The expressions in a disable condition are evaluated using
  the current values of variables (not sampled)".
- 16.5 L21459: "The assertions are evaluated during the Observed region."
- 16.13 L24455-24456: "If prior to the completion of that evaluation the
  disable condition becomes true, then the overall evaluation of the property
  results in disabled."
- 16.6 L21563-21565: "If a sampled value function other than $sampled (see
  16.9.3) is used in an expression in a disable condition, the sampling clock
  shall be explicitly specified in the actual argument list."

`a` counts the posedges (sampled value `n` at the edge at `10n + 5`); every
action prints the current `a`, one higher.

| Assertion | Reset | Result |
| --- | --- | --- |
| `p_a` | `r_a` set by NBA at `a == 3`, released by NBA at `a == 4` | the `a == 4` attempt sees `r_a == 0` and fails: `45000 p_a fail a=5` |
| `p_b` | `r_b` set by NBA at `a == 5` | the `a == 5` attempt sees `r_b == 1`: disabled, no output |
| `p_c`, `p_c2` | `r_c` pulses from 70 to 72 | the attempt of 65 is pending: disabled; the attempt of 55 ended at 65 first: `65000 p_c2 fail a=7` |
| `p_d`, `p_d2` | `r_d` released by a blocking assignment at `a == 7` | `75000 p_d fail a=8`; at `a == 6` `r_d` holds |
| `p_e` (`chk`), `p_e2` | `default disable iff (r)`, `r_e` set by NBA at `a == 7`, released at `a == 8` | `85000 p_e fail a=9`; `p_e2` at `a == 7` disabled |
| `p_f`, `p_f2` | `$rose(r_f, @(posedge clk))`, `r_f` set by NBA at `a == 2` | true at the `a == 3` edge only: `p_f` disabled, `p_f2` (`a == 2`) fails at 25000 |
| `p_g` | `r_g \|\| $rose(r_g, @(posedge clk))`, set at `a == 8` | the `a == 9` attempt is disabled |
| `c_h` (`cchk`, through a port) | `r_h` released by a blocking write in an `initial` that the `a == 5` edge wakes | the cover attempt of that edge runs: `55000 c_h hit a=6` |

| Fixture | Checks |
| --- | --- |
| `disable_condition_current_values` | The table above. |

## 6. Named sequence instances with arguments as implication operands

A named sequence instance whose body is one Boolean expression, used as an
operand of `|->` or `|=>`, stopped compilation (CODEGEN-001). Its body is now
lowered with the formals bound to the actuals; an instance with a local
variable formal uses the sequence engine, which keeps attempt-local
variables.

- 16.8 L21972: "A named sequence may be instantiated anywhere that a
  sequence_expr may be written".
- 16.8.2 L22217-22219: "A formal argument of a named sequence may be
  designated as a local variable argument by specifying the keyword local in
  the port item, followed optionally by one of the directions input, inout,
  or output."
- 16.13.6 L24583-24584: "The implication construct specifies that the
  checking of a property is performed conditionally on the match of a
  sequential antecedent".

`a` counts the posedges and `b` steps by 10; `b == 99` never holds.

| Fixture | Checks |
| --- | --- |
| `sequence_instance_operands` | Antecedent `s_is(a, 3)` (fails at 35000), consequent `s_is(b, 99)` (45000), `\|=>` with instances on both sides (65000), a nested instance (65000), a `local input` formal (75000), a typed formal (25000), an expression actual `a + 1` (95000), an instance without arguments (15000), a two-cycle body (45000), an instance in a named property (85000), a passing implication and a cover whose consequent holds at 65000. |

## 7. Continuous assignments to variables through runtime selects

A continuous assignment to a variable through a select whose index or bound
is not a constant expression is now a located error at that target (decision
SB-D2); constant selects, including constant function calls, enumeration
constants, array queries and genvars, stay legal. An output port connected to
such a select is an implied continuous assignment that llg keeps (A19-D95).

- 10.2 Table 10-1 L12727-12730, continuous assignment left-hand sides: "Net
  or variable (vector or scalar)", "Constant bit-select of a vector net or
  packed variable", "Constant part-select of a vector net or packed
  variable", "Concatenation or nested concatenation of any of the above
  left-hand sides".

| Fixture | Location | Checks |
| --- | --- | --- |
| `constant_select_continuous` | | Legal constant selects: `xxxxx0xx xx10xxxx xxxx1xxx xx10xxxx xxxx0xxx xxxxxx01 5a x5`, then the inverted values. |
| `neg_runtime_select_continuous_bit` | 10:10 | `assign v[i] = x` |
| `neg_runtime_select_continuous_concat` | 10:14 | `v[i +: 2]` inside a concatenation target |
| `neg_runtime_select_continuous_member` | 12:10 | `s[i].lo`, a member of an element a variable selects (the bit of a constant element `arr[2][j]` after it is rejected too) |
