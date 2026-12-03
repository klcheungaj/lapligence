# simb-defects-2: defects found while running a user design

Reduced cases of defects found on the way, one group per defect. Every
`.out` file is the output of an industry-standard simulator on the same
source. Positive sources run through the public CLI in both optimizer modes
and, where it changes the generated model, with `--vpi`
([suite](../../../../sim_feature_completion/ki_simb_defects_2.rs)). Line
numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

## 1. Long zero-time computations run to completion

A testbench that builds its expected data in one time step (an automatic
function with nested loops, called from a harness process through a helper
instance) stopped with "nonconvergent zero-time execution" once one process
had run 10,000,000 loop iterations in that time step. Nothing in the
computation repeats: it terminates, as it does on other simulators. There is
no default step limit now; `LLG_PROCESS_STEP_LIMIT` sets one (decision
SB-D3).

- 12.7.1 L18071-18072: "Evaluates an expression. If the result is zero, the
  for-loop shall exit. If it is not zero, the for-loop shall execute its
  associated statement(s) and then perform step c)."
- 9.2.2.1 L11135-11136: "If an always procedure has no control for
  simulation time to advance, it will create a simulation deadlock
  condition."; 12.7.6 L18286-18288: "To avoid a zero-delay infinite loop,
  which could hang the simulation event scheduler, the forever loop should
  only be used in conjunction with the timing controls or the disable
  statement." The text bounds no terminating computation.

| Fixture | Checks |
| --- | --- |
| `long_zero_time_computation` | Two harnesses each call `u_t.build(N)` at time 3: 16 loop iterations per item, 12,800,000 for `u_h0` (N = 800,000) and 11,200,016 for `u_h1` (N = 700,001), all in one time step. The totals are the base-3 digit sums of `i % 243` over `i < N` (each residue cycle of 243 sums to 1215): `3 u_h0 ok=1 total=3999918`, `3 u_h1 ok=1 total=3499920`, then `4 done`. Nearest variant: with `LLG_PROCESS_STEP_LIMIT=1000000` the run stops in `u_t.build` at time 3 with no output. |

## 2. Drivers released together leave no intermediate value

Two tri-state drivers with equal turn-off delays drive opposite values onto a
pulled-up net. When they are released in the same time step, both updates
mature at the same time. llg resolved and published the net after the first
of them whenever the second wrote a bit the first had written, so the net
passed through the value of the driver released second: a `negedge` (x to
0) before the `posedge` to the pull-up value, for one declaration order of
the drivers. Now every driver update due at one time takes effect before the
net is resolved again (decision SB-D4).

- 4.7 L3465-3466: "One source of nondeterminism is the fact that active
  events can be taken off the Active or Reactive event region and processed
  in any order."
- 28.16 L48381: "The third delay refers to the transition to the
  high-impedance value."; L48369-48370: "Net delays refer to the time it
  takes from any driver on the net changing value to the time when the net
  value is updated and propagated further."

| Fixture | Checks |
| --- | --- |
| `released_drivers` | `pad` has the driver of 1 declared first, `pad2` the driver of 0. Switched on (1 to x, `negedge`), then off at 20, 40 and 60 by one write of `oe`, by two writes with bit 1 first and with bit 0 first: each release adds one `posedge` and one change and no `negedge` on either net (`neg=1 pos=2 chg=4` at 22000, ..., `neg=4 pos=4 chg=12` at 72000). Nearest variant: released 1 ns apart at 80 and 81, the net takes the value of the driver still on, so `neg=5 pos=5 chg=14` at 83000. With `--vpi` too. |

## 3. Constant system functions in continuous-assignment selects

`assign v[$clog2(W) - 1:0] = x;` stopped with CODEGEN-001: lowering
evaluated select bounds again with its own evaluator, which has no `$clog2`
or most other constant system functions, no constant function calls and no
array queries. The frontend already folds every constant selector it binds,
so lowering now reads that value (`Db::folded_integer`) in every select,
target or operand. The two guards that then remained for such selectors
("requires constant select indices") are gone. A net target whose constant
selector has unknown bits drives no bit (simb-defects-3).

- 11.2.1 L14150-14152: "The operands of a constant expression consist of
  constant numbers, strings, parameters, constant bit-selects and
  part-selects of parameters, constant function calls (see 13.4.3), and
  constant system function calls only."
- 11.2.1 L14156-14157: "When used in constant expressions, these function
  calls shall be evaluated at elaboration time."
- 10.2 Table 10-1 L12727-12729: continuous assignment left-hand sides "Net
  or variable (vector or scalar)", "Constant bit-select of a vector net or
  packed variable", "Constant part-select of a vector net or packed
  variable".
- 6.5 L4657-4659: "it shall be an error to have multiple continuous
  assignments or a mixture of procedural and continuous assignments writing
  to any term in the expansion of a written longest static prefix of a
  variable".
- 11.5.1 L15784-15786: "a part-select that is x or z shall yield the value
  x when read and shall have no effect on the data stored when written."

| Fixture | Checks |
| --- | --- |
| `constant_selects` | Variable `v` and net `n` targets selected through `$clog2`, `$bits`, `$size`, `$high`, a constant function call, an enumeration constant and a genvar, an element select `arr[$clog2(W) - 2]`, a concatenation target and operand selects `x[$clog2(W) - 1:0]`, `x[$clog2(W) + 1 -: $clog2(W)]`: `v=0101101001011010` is `x[7:4]`, `x[3]`, `x[2]`, `x[1:0]`, `x[7:4]`, `x[3:0]` from bit 15 down. No `LINT-005`: the selects of one target are disjoint. With `--vpi` too. |
| `constant_select_pattern` | The same design with the assignment pattern target `'{p[$clog2(W) - 1], q} = pair` (10.9) instead of the concatenation; same output (the reference has no pattern target in a continuous assignment, so this output is the reference's for `constant_selects`). |
| `neg_overlapping_variable_selects` | Nearest variant: `v[$clog2(W) - 1 +: 2]` (4:3) overlaps `v[$clog2(W) - 1:0]` (3:0), two continuous assignments to bit 3 of a variable: CODEGEN-002 at 10:12, as the reference also rejects it. |
| `unknown_constant_net_select` | Nearest variant: `n[UNKNOWN]` with `UNKNOWN = 2'bx1` writes nothing (11.5.1), so the driver drives no bit of `n` and `n` is `0zzz` from its other driver; the same select of the variable `v` writes nothing and `v` stays `xxxx`. The output is the reference's. Until simb-defects-3 llg rejected the net form as unsupported; `ki_simb_defects_3/unknown_constant_net_select` covers the other select forms. |

## 4. Disjoint constant selects are one driver each (LINT-005)

`multi-driver` (LINT-005) already counted drivers per constant bit range,
but read only literal selectors: `assign v[K] = a; assign v[K + 3 -: 2] = b;`
with a parameter `K`, or `assign w[g]` in a generate loop, counted as whole
drivers of `v` and `w` and were reported. Selectors the frontend folds now
count as constant (`Db::folded_integer`).

- 6.5 L4653-4655: "elements of a structure or array can be assigned with
  multiple continuous assignments, provided that each element is covered by
  no more than a single continuous assignment."

| Fixture | Checks |
| --- | --- |
| `disjoint_selects` | `v[K]`, `v[K + 3 -: 2]`, `v[K + 4 +: 2]`; `w[g]` per generate iteration and `w[$clog2(W) +: 4]`; net `n[2 * g +: 2]` and `n[7:$clog2(W)]`: no `LINT-005`, and `v=1011x0xx w=1001xx10 n=11001001` as the reference prints. |
| `overlapping_net_selects` | Nearest variant: `n[K +: 2]` and `n[K + 1]` both drive bit 3 of a net, so `LINT-005` stays (`n` has 3 drivers, with `n[1:0]`) and the net resolves `1` and `0` to `x` there: `n=zzzzx001`. |

## 5. SB-D2 in the language server

The SB-D2 check (a continuous assignment to a variable through a run-time
select) ran only in lowering, so `llg_ls` did not report it. The predicate is
`Db::runtime_selected_continuous_target` and the text
`design_checks::RUNTIME_SELECTED_CONTINUOUS_TARGET`;
`design_checks::runtime_selected_continuous_targets` gives the findings
`llg_ls` publishes (`CODEGEN-002`, source `llg`, at the selecting target),
and lowering reports the same text. Tests:
`runtime_selected_continuous_targets_publish_codegen_002` (llg_ls) and
`runtime_selected_continuous_targets_are_found_where_instantiated`
(`core::design_checks`, an untaken generate branch has no finding); the
simulator cases stay in [ki_simb_defects](../ki_simb_defects/readme.md).
