# time_step fixtures

The step loop of the runtime visits only regions that hold work: a summary
word of the regions with queued processes, region callbacks due now, pending
combinational members (Active) and switch work held for the first region that
may update nets (`src/sim/rt/scheduler/scheduler.c`). These fixtures put work
into one region at a time, each region with a single printer, so the position
of every line follows from the region order alone
(`tests/sim_time_step.rs`, both optimizer modes). The `.out` files hold the
industry-standard behaviour.

Clauses (`SystemVerilog-1800-2009.txt`):

- 4.4.2.3 (L3150-3155): "The Inactive region holds the events to be evaluated
  after all the Active events are processed." and "an explicit #0 delay
  control requires the process to be suspended and an event to be scheduled
  into the Inactive region of the current time slot".
- 4.4.2.4 (L3158-3161): "The NBA (nonblocking assignment update) region holds
  the events to be evaluated after all the Inactive events are processed."
- 4.4.2.5 (L3168-3169): "During property evaluation, pass/fail code shall be
  scheduled in the Reactive region of the current time slot."
- 4.4.2.8 (L3204-3205): "a nonblocking assignment creates an event in the
  Re-NBA update region".
- 4.4.2.9 (L3208-3210): "$monitor, $strobe and other similar events are
  scheduled in the Postponed region."
- 4.5 (L3383-3402): `execute_time_slot` runs Active through Post-Observed
  until empty, then Reactive through Post-Re-NBA, and repeats "while (any
  region in [Active ... Pre-Postponed] is nonempty)" before
  `execute_region (Postponed)`.
- 24.3.1 (L43248-43249, L43267): program statements sensitive to design
  signals "are scheduled in the Reactive region"; "Nonblocking assignments in
  program code schedule their updates in the Re-NBA region."
- 28.8 (L47365): "The bidirectional pass switches shall not delay signals
  propagating through them."

`every_region.sv`: sixteen registers `v_i` start at `i` and add `i + 1` at
each rising edge of a 10 ns clock (edges at 5, 15, ...). At an edge, in order:
the Active printer `A` and the `#0` printer `I` see the old values; the NBA
updates; `N` (woken by `r[15]`) sees the new `r[15]`; the program's `R` runs in
Reactive and issues `q <= r0 + 100` in Re-NBA, which wakes `Q` in Active again;
`$strobe` (`S`) prints last with the step's final values. `R` prints while
`cyc < 3` read after the NBA, so not at 25. After 2,000 edges at 20,001 ns:
`cyc = 2000`, `r15 = 15 + 2000 * 16 = 32015`, the assertion passed 2,000
times, and `sum` is the XOR over k of `(k + 2000 (k + 1) + k) mod 2^16`,
`0280`. At 1 ns the tran pair has carried `a = 1` to `b`, and `w`, driven 0
and 1 with equal strength, is `x`.
