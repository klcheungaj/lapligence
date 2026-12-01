# Concurrent assertion fixtures

These fixtures exercise the H20 concurrent-assertion, H21 sampled-value, H22
sequence, H23 property-composition, H24 bounded local-state, and H25
clock/control domains in both optimizer modes: one explicit packed signal clock,
sampled
`|->`/`|=>` implications, Preponed sampling across NBA updates, asynchronous
single-signal `disable iff`, overlapping attempts, Reactive actions, vacuity
accounting, pending-attempt disposal at end of simulation, `##` concatenation,
all sequence repetition kinds including unbounded ranges, Boolean sequence
composition, and `first_match` endpoint selection. H24 adds Slang-owned
sequence locals, per-attempt local input-formal captures, ordered local
match-item assignments and increments, and overlapping-attempt isolation.
`h24_branch_locals.sv` additionally checks that distinct `or` sequence threads
retain independent local snapshots at a common endpoint, while
`h24_formal_default.sv` covers a typed local input formal with a declaration
default. Existing fixtures also cover
explicit/default sampled clocks, initial/gated history, global-clock
status/history, and LSB/X/Z edge rules. `procedural_past.sv` checks that
`$past` counts only clock time steps strictly before the evaluating one, both
between edges and in an edge's own time step. H25 adds legal clock-flow across
`##0`/`##1` multiclock sequence segments, nearest default-clock inheritance,
conditional properties, and accept/reject controls with synchronous forms.

Output/inout/ref formal copy-out, delayed or nested local-formal invocations,
selected-local lvalues, repeated match-item bodies, unsupported temporal
property operators and complex sampled clock events remain intentionally
rejected with source-bearing diagnostics. Future global sampled-value
functions run since ADV-014 (`feature_completion/adv_014`). H26 adds bounded blocking `expect`, `$asserton`/`$assertoff`/
`$assertkill`, the level-0 ON/OFF/KILL `$assertcontrol` forms, and sequence
`.matched` endpoint evaluation; invalid control arguments and non-hierarchical
scopes are also rejected. The 2009 pass/fail/vacuity action controls are
covered by `feature_completion/sim_039`. Named sequence/property instances, declaration
defaults/named arguments, one-cycle property
`not`/`and`/`or`/`iff`/`implies` composition, and inherited `disable iff`
metadata are covered by `property_instances.sv`.
`recursive_instance.sv` (a recursive property with its own clock, 16.13.17)
and `juxtaposed_clock_instance.sv` (a property clock that nullifies the
call-site clock, 16.14.3), rejected before ADV-013, now run; ADV-013's
fixtures hold the full multiclock and recursion witnesses.
`h25_unsupported_multiclock.sv` keeps the illegal `##2` cross-clock boundary
(16.14.1) as a source-bearing rejection.

`clock_fanout.sv` counts the results of seven assertions on two clocks that
never tick together, while a signal that clocks nothing changes every time
unit. Its expected counts rest on these lines of
`SystemVerilog-1800-2009.txt`:
- 16.5.1 (line 21447): "All variables in a concurrent assertion use the value
  sampled in the Preponed region of a time slot" (tick k of the first clock
  samples the count before its increment).
- 16.14.1 (lines 25857-25860): "The single delay indicated by ##1 is
  understood to be from the end point of the first sequence, which occurs at
  a tick of the first clock, to the nearest strictly subsequent tick of the
  second clock, where the second sequence begins."
- 16.9.3 (lines 22686-22688): "The change (or lack of change) is determined
  by comparing the sampled value of the expression from the Preponed region
  of the current time step with the sampled value of the expression from the
  Preponed region of the most recent strictly prior time step in which the
  clocking event occurred." and (lines 22769-22771): "If there do not exist
  k strictly prior time steps in which the event ev iff expression2
  occurred, then the value returned from the $past function is the result of
  evaluating expression1 using the initial values of the variables
  comprising it."
- 16.13 (lines 24455-24457): "If prior to the completion of that evaluation
  the disable condition becomes true, then the overall evaluation of the
  property results in disabled. [...] A disabled evaluation of a property
  does not result in success".
