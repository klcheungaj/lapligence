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
