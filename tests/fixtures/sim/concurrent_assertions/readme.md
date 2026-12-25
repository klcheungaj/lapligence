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

## Function calls (simb-assert)

`function_calls.sv` calls functions in every Boolean position of concurrent
assertions; its expected output is the reference run of the same file. The
reference rejects the class-scope call of `p_class` (its own limitation:
"Expressions involving ... dynamic SystemVerilog types are not allowed"), so
that run omitted the `p_class` assertion; `p_class` compares `2 * a` with
itself and never fails, so its line stays empty. Clauses
(`SystemVerilog-1800-2009.txt`):

- 16.6 L21546-21549: "Expressions are allowed to include function calls, but
  the following semantic restrictions are imposed: — Functions that appear
  in expressions shall not contain output or ref arguments (const ref is
  allowed). — Functions shall be automatic (or preserve no state
  information) and have no side effects."
- 16.6 L21556-21557: "The Boolean expressions used in defining a sequence or
  property expression shall be evaluated over the sampled values of all
  variables (other than local variables as described in 16.10)". Every
  `p_*` time follows from the sampled `a` (incremented by a nonblocking
  assignment at each posedge, so `a` is (t - 5) / 10 at posedge t). The
  text does not say what a called function's body reads: `function_call_bodies.sv`
  (expected output: the reference run of the same file) has bodies that read
  module variables, which take current values in an assertion operand
  (`plain` fails at every clock) and sampled ones in the argument of
  `$sampled` and `$past` and `$stable` (decision AC-D1).
- 16.6 L21561: "The expressions in a disable condition are evaluated using
  the current values of variables (not sampled)". `rst` rises by a
  nonblocking assignment at 35 ns, the posedge where `a` is 3: the current
  value disables `p_dis` and the `default disable iff` of `c_dd` there, so
  both lists stay empty (sampled values would fail at 35).
- 16.9.3 L22762: "expression1 and expression2 may be any expression allowed
  in assertions" (`p_past`).
- 16.9.4 L22888: "$future_gclk ( expression )", with no restriction on a call
  in the argument beyond 16.9.3. `function_call_future.sv` checks each call
  form against the same expression written inline (both fail twice, where
  `a` steps by 2); the reference needs an extra option for these functions,
  so this file has no reference run.

The negative fixtures keep located errors: `function_call_writes`,
`function_call_display`, `function_call_static_local` and
`function_call_random` break the 16.6 side-effect and state rule (decision
AC-D2); `function_call_queue_read` reads a queue in the called body, which
llg does not evaluate in an assertion call (16.6.1 L21592-21593 lists
"Associative arrays" and "Dynamic arrays" among the types not allowed in
assertion expressions); `function_call_output` is the frontend's
rejection of an output formal (16.6 L21547-21548).

`clock_marks.sv` (expected output: the reference run of the same file) has
two hundred assertions on two clocks of different rates, registered
alternately, one on the other edge and a cover on either edge; the Observed
pass visits only the assertions an edge reached (marked per clock edge).
- 16.5 L21444: "a concurrent assertion is evaluated only at the occurrence
  of a clock tick". The fast-clock failures at 7, 11, 13 and 45 ns and the
  slow-clock failures at 21 and 45 ns (where both clocks tick) are the only
  ones; the `negedge` assertion fails once, at 12 ns.
- 16.13 L24455-24457: "If prior to the completion of that evaluation the
  disable condition becomes true, then the overall evaluation of the
  property results in disabled." The reset pulse at 24-26 ns disables the
  slow attempts begun at 15 and 21 ns, so `g[49].a_s` (whose attempt of 21 ns
  would fail at 33 ns) reports nothing.

`constant_properties.sv` (expected output: the reference run of the same
file) holds parameter checks written as concurrent assertions: an `assert`
or `assume` of a constant that holds, with no pass action, is not evaluated
(`IrModel::evaluated_assertions`), and every other constant keeps its
results. Lines of `SystemVerilog-1800-2009.txt`:
- 16.15.5 L26683-26684: "a new evaluation attempt of the underlying
  property_spec begins at every occurrence of its leading clock event." Six
  ticks (5 to 55 ns) give `pass 6` and `cover 6`, and `late`'s assert, whose
  `LAT` is 3, fails six times.
- 16.15.1 L26430-26433: "When the property for the assert statement is
  evaluated to be true, the pass statements of the action block are
  executed. When the property for the assert statement is evaluated to be
  false, the fail statements of the action_block are executed. When the
  property for the assert statement is evaluated to be disabled, no
  action_block statement is executed." `good` reports nothing; `a_dis` fails
  from 15 ns only, its attempt of 5 ns being disabled (`dis 5`).
- 16.6 L21538-21540: "if the expression evaluates to X, Z, or 0, then it is
  interpreted as being false. Otherwise, it is true." `1'bx` fails at each
  tick (`x 6`); `2'b1x` holds (`half 0`).
- 9.4.2.3 L11987-11988 and decision AA-D2: the `iff` of the leading clock
  keeps the edge of 5 ns, where `rst` holds, from being a tick (`gated 5`).
- 20.11 L35048: "$assertoff shall stop the checking of all specified
  assertions until a subsequent $asserton"; L35058: "$asserton shall reenable
  the execution of all specified assertions." `$assertoff(0, bad)` at 32 ns
  stops the attempts of 35 and 45 ns, `$asserton` at 52 ns resumes them
  (`bad 4 4`).

`predicate_records.sv` (expected output: the reference run of the same file)
registers 1,200 predicate assertions in a generate loop beside a sequence
and a property assertion, all on one clock: records in eight blocks, the
last of the largest size, `|=>` attempts that live one clock and are reused
after they end, and attempts ended by a disable pulse and by `$assertkill`.
Lines of `SystemVerilog-1800-2009.txt`:
- 16.13.6 L24623-24625: "For nonoverlapped implication, the start point of
  the evaluation of the consequent property_expr is the clock tick after the
  end point of the match." Each `a_next` attempt tests its consequent one
  tick after its antecedent matched and stays pending in between
  (`next 164`).
- 16.13 L24455-24456: "If prior to the completion of that evaluation the
  disable condition becomes true, then the overall evaluation of the
  property results in disabled." The pulse at 201-209 ns discards the
  attempts begun at 195 ns and disables the tick at 205 ns.
- 20.11 L35054-35055: "$assertkill shall abort execution of any currently
  executing specified assertions and then stop the checking of all
  specified assertions until a subsequent $asserton." The kill at 142 ns
  ends the attempt `g[77].a_next` began at 135 ns, which would fail at
  145 ns; without the kill the count is 165.

`generate_selectors.sv` (expected output: the reference run of the same file)
names assertions in loop generate instances and a named conditional generate
block in `$assertkill`, `$assertoff` and `$asserton`. A concurrent
assertion's registered scope is its `%m` scope, and a selector names a loop
generate instance as `g[1]` with no level for the loop construct, so both
spell `tb.g[1].a_gen`. Lines of `SystemVerilog-1800-2009.txt`:
- 27.4 L46317-46320: "For each block instance created by the generate loop,
  the generate block identifier for the loop is indexed by adding the
  “[genvar value]” to the end of the generate block identifier. These names
  can be used in hierarchical path names (see 23.6)."
- 20.11 L35054-35055: "$assertkill shall abort execution of any currently
  executing specified assertions and then stop the checking of all
  specified assertions until a subsequent $asserton." The kill at 37 ns
  ends the attempt `g[1].a_gen` began at 35 ns; `g[0].a_gen`'s fails at
  45 ns (`gen 1`), and `g[0].a_imm`, turned off, does not fail at 50 ns
  (`imm 1`).

`batched_predicates.sv` (expected output: the reference run of the same file;
the `$finish(2)` statistics are llg's) runs predicate assertions led by four
clock edges, seventy of them on one edge, beside assertions whose property
calls a function on the same clock, and turns some off, kills and disables
them after a clock tick in its time step and between ticks. llg evaluates the
first tick of such predicate attempts in line per clock edge; the results,
their order and the vacuity count are those of every other predicate
assertion. Lines of `SystemVerilog-1800-2009.txt`:
- 4.4.2.5 L3168-3169: "The Observed region is for evaluation of property
  expressions when they are triggered. During property evaluation, pass/fail
  code shall be scheduled in the Reactive region of the current time slot."
  The failures of 465 ns report in declaration order, `o2` and `o4` calling
  `differs` between the others.
- 16.15.8 L27340-27342: "An evaluation attempt of a property of the form
  sequence_expression |-> property_expr is nonvacuous if, and only if, there
  is a successful match of the antecedent sequence_expression and the
  evaluation attempt of property_expr that starts at the end point of the
  match is nonvacuous." Each false antecedent counts one vacuous success.
- 16.6 L21539-21540: "if the expression evaluates to X, Z, or 0, then it is
  interpreted as being false. Otherwise, it is true." `a_x` fails at every
  tick and `a_x_ante` succeeds vacuously (`x 76`).
- 16.13.6 L24623-24624: "For nonoverlapped implication, the start point of
  the evaluation of the consequent property_expr is the clock tick after the
  end point of the match." `c_kill`, `c_pending` and `c_dis` fail one tick
  after their antecedent matched.
- 20.11 L35048-35049: "$assertoff shall stop the checking of all specified
  assertions until a subsequent $asserton. An assertion that is already
  executing, including execution of the pass or fail statement, is not
  affected." Turned off after the tick of 195 ns, `c_off` does not fail
  there while `c_pending`'s attempt of 185 ns does.
- 20.11 L35054-35055: "$assertkill shall abort execution of any currently
  executing specified assertions and then stop the checking of all
  specified assertions until a subsequent $asserton." The kills after the
  tick of 195 ns and at 268 ns end `c_kill`'s attempts of 185 and 265 ns.
- 16.13 L24455-24456: "If prior to the completion of that evaluation the
  disable condition becomes true, then the overall evaluation of the
  property results in disabled." The pulse at 209-211 ns ends `c_dis`'s
  attempt of 205 ns; `dis` high from 248 to 268 ns ends the attempt of
  245 ns and disables the ticks of 255 and 265 ns.

`settled_predicates.sv` (expected output: the reference run of the same file;
the `$finish(2)` statistics are llg's) holds the inputs of predicate
assertions for many clock ticks, then changes them: plain signals, an NBA
register, a 128-bit vector, an indexed array cell and its index, the sampled
history of `$past` and of the value change functions, a gated `$past` and one
of another clock, x and z values, a change that returns within its time step,
a `disable iff` condition and `$assertoff`/`$asserton`. llg repeats a batched
assertion's last quiet outcome (a vacuous success, a pass, no attempt while
disabled) without evaluating it until one of its sampled inputs or its
disable condition changes; every result and the vacuity count are those of
evaluating each tick. Lines of `SystemVerilog-1800-2009.txt`:
- 16.5.1 L21447: "All variables in a concurrent assertion use the value
  sampled in the Preponed region of a time slot". `a_vac` fails at 105 and
  115 ns, after `a` rose at 100 ns; the pulse of `g` at 700 ns is no sample,
  so `a_glitch` never fails.
- 16.9.3 L22767-22770: "$past returns the value of expression1 that was
  sampled in the Preponed region of a particular time step strictly prior to
  the one in which $past is evaluated. If number_of_ticks equals k and if ev
  is the event expression underlying clocking_event, then the particular
  time step is the kth strictly prior time step in which the event ev iff
  expression2 occurred." `a_pastc` reads only the history of `c` and fails
  two ticks after it, at 225 to 245 ns; `a_gate` fails from 825 to 845 ns
  on the sample of the gated tick of 815 ns; `a_clk2` fails at 875 and
  885 ns on samples of `clk2`.
- 16.9.3 L22686-22688: "The change (or lack of change) is determined by
  comparing the sampled value of the expression from the Preponed region of
  the current time step with the sampled value of the expression from the
  Preponed region of the most recent strictly prior time step in which the
  clocking event occurred." `a_rose` fails at 205 ns, `a_fell` at 235 ns,
  `a_stable` at 305 and 325 ns.
- 16.6 L21539-21541: "if the expression evaluates to X, Z, or 0, then it is
  interpreted as being false. Otherwise, it is true." `a_x` fails only at
  725 ns, while `xin` is 1.
- 16.12 L21560: "The expressions in a disable condition are evaluated using
  the current values of variables (not sampled)". `a_dis` starts no attempt
  while `en` holds and fails at 545, 555 and 605 ns, after `en` fell.
- 20.11 L35047 and L35058: "$assertoff shall stop the checking of all
  specified assertions until a subsequent $asserton", and "$asserton shall
  reenable the execution of all specified assertions." `a_ctl` fails at 625
  and 655 ns but not while it is off.

`followed_domains.sv` (expected output `followed_domains.out`: the reference
run of the same file) prints, at every rising clock edge, what sampled value
functions in procedural code return while their arguments hold for many ticks
and then change: `$past` of a 1-bit signal at depths 1, 2 and 4, of an
expression of two signals, of a 100-bit vector and of a part of it three
ticks back, of an indexed array cell whose cell and index change, the value
change functions of a register and of the vector, a gated `$past` and one of
another clock, x and z values and a pulse that returns within its time step.
llg takes the newest sample again, without evaluating the argument, at a tick
none of whose sampled inputs changed since the last evaluation; every line is
the reference's. Lines of `SystemVerilog-1800-2009.txt`:
- 16.9.3 L22640-22641: "The use of these functions is not limited to
  assertion features; they may be used as expressions in procedural code as
  well." L22654-22655: "If called in a procedural block, the inferred clock,
  if any, for the procedural code (see 16.15.6) is used." Each call samples
  on the `always @(posedge clk)` event.
- 16.9.3 L22767-22770: "$past returns the value of expression1 that was
  sampled in the Preponed region of a particular time step strictly prior to
  the one in which $past is evaluated. If number_of_ticks equals k and if ev
  is the event expression underlying clocking_event, then the particular
  time step is the kth strictly prior time step in which the event ev iff
  expression2 occurred." `a` set at 20 ns shows at 35, 45 and 65 ns for
  depths 1, 2 and 4; `mem[idx]` shows `f` at 265 and 275 ns, `5` at 285 ns
  and `9` at 305 ns; the gated `$past(c, 1, en)` reads the tick of 325 ns
  (the only one with `en` and `c` high) from 335 to 365 ns; `$past` of `k`
  on `clk2` is 1 only at 395 ns; the pulse of `a` at 400 ns is no sample.
- 16.9.3 L22686-22688: "The change (or lack of change) is determined by
  comparing the sampled value of the expression from the Preponed region of
  the current time step with the sampled value of the expression from the
  Preponed region of the most recent strictly prior time step in which the
  clocking event occurred." `$rose(c)` holds at 105 and 325 ns, `$fell(c)`
  at 135 and 355 ns.

`registration_tables.sv` (expected output: the reference run of the same
file) declares 1100 loop generate blocks, each with one assertion over its
own signal: batched `$rose` asserts, covers with a pass action, sequence
asserts and `disable iff` asserts in turn. The model registers its sampled
signals and its assertions from more than one table of rows, and a member
of a batch takes the position of its row. Lines of
`SystemVerilog-1800-2009.txt`:
- 27.4 L46110: "A loop generate construct permits a generate block to
  be instantiated multiple times". Each instance's assertion reports its own
  index: blocks 0-3 lie in the first table, 1023 at its end, 1024-1026 and
  1099 in the second.
- 16.15.1 L26431-26432: "When the property for the assert statement is
  evaluated to be false, the fail statements of the action_block are
  executed." The asserts of blocks 0, 2, 3, 1023, 1024, 1026 and 1099 fail
  one at a time.
- 16.15.3 L26606-26607: "The pass statement shall be executed in the
  Reactive region of the time step in which the corresponding evaluation
  attempt succeeds." The covers of blocks 1 and 1025 report their match.
- 16.13 L24455-24456: "If prior to the completion of that evaluation the
  disable condition becomes true, then the overall evaluation of the
  property results in disabled." Block 1099 does not fail while `rst` is
  high.
- 20.11 L35048 and L35058: "$assertoff shall stop the checking of all
  specified assertions until a subsequent $asserton", and "$asserton shall
  reenable the execution of all specified assertions." The assertions of
  blocks 1024 and 1025, turned off by name, report again only after
  `$asserton`.

`shared_actions.sv` (expected output: the reference run of the same file)
declares six loop generate blocks, each with a plain assert with a pass and
a fail action, an assert whose fail action waits before it reports, a
negated sequence and an assert in an `always` procedure; the actions of the
six blocks differ only in the block's own index, parameter and variable, so
the model runs one shared body per action with the block's record. Lines of
`SystemVerilog-1800-2009.txt`:
- 27.4 L46110: "A loop generate construct permits a generate block to be
  instantiated multiple times". Every report names its own block's `i`, `K`
  and `mine`.
- 16.15.1 L26430-26432: "When the property for the assert statement is
  evaluated to be true, the pass statements of the action block are
  executed. When the property for the assert statement is evaluated to be
  false, the fail statements of the action_block are executed." Each block
  counts its own passes; blocks 2, 4 (twice) and 0 fail.
- 4.4.2.6 L3187-3188: "the code in action blocks of concurrent assertions are
  scheduled in the Reactive region". The delayed fail action of block 3
  reports 2 ns after its failure.
- 16.13.2 L24535 and L24537-24538: "A property is a negation if it has the
  form not property_expr", "if property_expr evaluates to true, then not
  property_expr evaluates to false". Block 4's signal holds for two cycles.
- 16.15.6 L26748-26751 and L26758-26759: "a procedural concurrent assertion
  is not immediately evaluated when reached in procedural code. Instead, the
  assertion ... [is] placed in a procedural assertion queue", "each pending
  procedural assertion instance ... shall mature". Block 5's assert is
  reached once and fails.

`registration_relocations.sv` (expected output: the reference run of the
same file) declares 1100 loop generate blocks, each with an assert or a
cover without an action block over sampled values of its own signal; no
assert fails. Its registration tables hold no address, so on Linux the
model has no load-time relocation in them
(`registration_tables_need_no_relocation_per_row`). Lines of
`SystemVerilog-1800-2009.txt`:
- 27.4 L46110: "A loop generate construct permits a generate block to be
  instantiated multiple times".
- 16.9.3 L22692 and L22694: "$rose returns true if the least significant
  bit of the expression changed to 1", "$fell returns true if the least
  significant bit of the expression changed to 0". No signal rises and falls
  at once, so the asserts hold.
- 16.15.1 L26432-26433: "When the property for the assert statement is
  evaluated to be disabled, no action_block statement is executed." The
  asserts are disabled while `rst` is high.
- 16.15.3 L26593: "A cover statement may have an optional pass statement."
  The covers have none.
