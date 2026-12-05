# simb-sampled: sampled read set, qualified case dispatch, value-queue pops

Fixtures of the simb-sampled task: each source runs through the public CLI in
both optimizer modes ([suite](../../../../sim_feature_completion/ki_simb_sampled.rs)).
Every `.out` file is the output of a trusted commercial simulator on the same
source (its own warning and assertion reports left out). Line numbers refer
to `docs/specification/SystemVerilog-1800-2009.txt`.

## `sampled_reads.sv`: what concurrent assertions and procedural code sample

The model registers a Preponed snapshot for exactly the signals rendered code
reads through it (`SampledReads` in `src/sim/emit_c/context.rs`), no longer for
every signal of a model with an assertion. The source reads, through the
snapshot: assertion operands and sequence operands, `$past`, `$rose`,
`$fell`, `$stable` and `$changed` in assertions and in procedural code, a real
variable, and the body of a function in a `$past` argument, which reads a
signal no assertion names (`hidden`). A function called outside a sampled
value function reads current values in its body (decision AC-D1), and the
disable condition reads current values; a signal only ordinary code reads
(`unread`) gets no snapshot. The run also goes through `--vpi`. Implications
count only failures: llg runs the pass statement of a vacuous success
(decision S38-D11), which not every simulator does.

- 16.5 L21447-21448: "All variables in a concurrent assertion use the value
  sampled in the Preponed region of a time slot with the exception of local
  variables, constant casts and automatic variables in procedural code".
- 16.6 L21556-21557: "The Boolean expressions used in defining a sequence or
  property expression shall be evaluated over the sampled values of all
  variables".
- 16.6 L21561: "The expressions in a disable condition are evaluated using the
  current values of variables (not sampled)".
- 16.9.3 L22669-22670: "The $sampled function returns the value of the
  expression sampled in the Preponed region of the simulation time step in
  which the function is called."
- 16.9.3 L22767: "$past returns the value of expression1 that was sampled in
  the Preponed region of a particular time step strictly prior to the one in
  which $past is evaluated."

## `sampled_clocking.sv`: default and global clocking

Assertions clocked by a default clocking block, `$past_gclk`, `$future_gclk`,
`$rising_gclk`, `$steady_gclk` and `$rose_gclk` on a global clocking
declaration, and a procedural `$changed` with an explicit clock, each reading
the snapshot of the signals it names.

- 14.12 L19836-19837: "One clocking block can be specified as the default for
  all cycle delay operations within a given module, interface, program, or
  checker."
- 16.9.4 L22916: "$future_gclk(v) is the sampled value of v at the next global
  clocking tick."

## `sampled_cells.sv`: array cells in sampled contexts

`$sampled` and `$past` of an element at a run-time index read the array's
Preponed cell image, which covers every cell. The bodies of functions in
sampled value function arguments reduce a whole array (`sum`), search one
(`inside`) and loop over a row; each takes the image too. Before this task a
reduction or search read its cells through the signal snapshot lookup (a
run-time error, "sampled value requested for an unregistered signal"), and a
loop in such a body jumped to a label its callback did not define (a C build
failure). Every call has an actual that changes at each clock, as the
trusted simulator evaluates such a call again only when an actual changes
(decision AC-D1).

- 16.9.3 L22669-22670 (above).

