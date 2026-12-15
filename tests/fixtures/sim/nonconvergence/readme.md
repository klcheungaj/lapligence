# Simulator nonconvergence regressions

These checked-in designs cover ordinary wait-free `always` repetition,
finite zero-time computation, and the distinct time-zero behavior of
`always_comb` and `always_latch` (IEEE 1364-2001 §9.9.2 and IEEE 1800-2009
§9.2.2.2–§9.2.2.3). The Rust suite invokes the public `llg` executable in both
optimized and `--no-opt` modes.

`LLG_ZERO_LOOP_LIMIT` bounds scheduler passes. `LLG_PROCESS_STEP_LIMIT` bounds
generated loop back-edges inside a coroutine (`LLG_NONCONVERGENCE_LIMIT` is an
alias); both require positive decimal `uint64_t` values. Setting only the
scheduler variable applies that value to the process budget as well. The
process budget is off unless one of them is set (decision SB-D3), so the
wait-free `always` test sets it.
`region_pass_boundary.sv` uses one finite `#0` yield to probe region budgets
1/2/3 with a separate process budget. The finite loop probes process budgets
199,999/200,000/200,001 for one below/at/above the selected test threshold.

`step_limit_sources.sv` charges steps of four kinds: a clock domain member's
turns (six at 10 ns, eight loop steps and one for the end of each turn), the
back-edges of the named `always` block `spin` (eight iterations at 20 ns, eight
loop steps and one for each back-edge), and the loops of the function `sum_to`
and of the process that calls it (150 steps each at 30 ns). As written, with no
limit, its output is `step_limit_sources.out`, the output of a trusted
commercial simulator. The test builds it once per optimizer mode and runs the
model with a limit from each source (`LLG_PROCESS_STEP_LIMIT`, the alias,
`LLG_ZERO_LOOP_LIMIT` alone, and each pair where one of them wins): 26, 62, 130
and 200 stop the member at the end of its third turn, `spin` at its seventh
back-edge, `sum_to` at its 131st step and the process loop at its 51st, after
the first 6, 26, 28 and 29 lines. `SystemVerilog-1800-2009.txt` 9.2.2.1
L11124-11125: "All forms of always procedures repeat continuously throughout
the duration of the simulation."; 12.7.1 L18071-18072: "If the result is zero,
the for-loop shall exit. If it is not zero, the for-loop shall execute its
associated statement(s) and then perform step c)."; 4.7 L3465-3466: "One
source of nondeterminism is the fact that active events can be taken off the
Active or Reactive event region and processed in any order." The limit itself
is llg's policy (decision SB-D3); the standard has none.
