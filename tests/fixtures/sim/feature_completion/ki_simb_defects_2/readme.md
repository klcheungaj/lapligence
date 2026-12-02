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
