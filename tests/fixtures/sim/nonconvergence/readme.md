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
