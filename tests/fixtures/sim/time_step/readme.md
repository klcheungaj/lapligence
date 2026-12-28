# time_step fixtures

The step loop of the runtime visits only regions that hold work: a summary
word of the regions with queued processes, region callbacks due now, pending
combinational members (Active) and switch work held for the first region that
may update nets (`src/sim/rt/scheduler/scheduler.c`); region callbacks,
inertial updates and switch work sit behind one word that says whether any
may exist, and delayed nonblocking updates join the NBA queue when time
advances to them. These fixtures put work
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

`rare_work.sv`: work that only some time steps hold. A clocked register `r`
adds 3 at each edge (5, 15, ...). `dl`'s update issued with a 10 ns delay at
an edge where `cyc % 3 == 0` matures at the next edge, where the same
procedure's untimed update of `dl` commits after it, so `dl` is 1 from 15 ns
and 4 from 45 ns; `late`'s 3 ns updates mature in steps of their own (8, 28,
48 ns). 10.4.2 L13170-13173 (as in `nba_shadows/readme.md`): "The order of
the execution of distinct nonblocking assignments to a given variable shall
be preserved."; 4.9.4 L3536-3538: "A nonblocking assignment statement (see
10.4.2) always computes the updated value and schedules the update as an NBA
update event, either in the current time step if the delay is zero or as a
future event if the delay is nonzero." `dly` follows `src` 3 ns later: the
rise at 22 ns shows at 25 and the fall at 31 at 34, while the 1 ns pulse at
12 ns, shorter than the delay, leaves `dly` at 0 (10.3.3 L12894-12895: "A
delay given to a continuous assignment shall specify the time duration
between a right-hand operand value change and the assignment made to the
left-hand side."; the text does not say what a pulse shorter than the delay
does, and the expected line is the reference simulator's). At 25 ns the
printer runs twice: after `dly`'s update and after the NBA region. The tran
pair carries `n1`'s driver to `n2` while `en` is set (9-21 ns and from 39
ns), `z` otherwise (28.8 L47365 above). The clocking block's `cb.r` is `r`
before the edge (14.3 L19506-19508: "A 1step input skew allows input signals
to sample their steady-state values in the time step immediately before the
clock event (i.e., in the preceding Postponed region)."). The expected output
is the reference simulator's.
