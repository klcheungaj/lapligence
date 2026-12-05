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

## `qualified_cases.sv`: `unique`, `unique0` and `priority` cases by value

A qualified `case`, `casez` or `casex` whose items are known constants of the
selector's width picks its item through the C `switch` of unqualified cases
(`case_dispatch` in `src/sim/emit_c/owned/statements.rs`): on a known selector
a `unique` or `unique0` case takes the number of items naming the value from
its label, and on an X or Z selector it compares every item; a `priority`
case stops at the first match. The violation reports are the same as before.
The source covers known, X and Z selectors, no matching item, several
matching items, an item naming one value twice (one match), a default, and
items that wait on a delay, in a task and in a process. llg reports a
violation when the statement executes; the trusted simulator reports the same
ten at the same times. No process resumes from an event control or `wait`
between a violation and the end of its time step, so the deferred reporting
of 12.5.3.1 drops none of them.

- 12.5 L17489-17493: "The case_expression shall be evaluated exactly once and
  before any of the case_item_expressions. The case_item_expressions shall be
  evaluated and then compared in the exact order in which they appear. [...]
  During the linear search, if one of the case_item_expressions matches the
  case_expression, then the statement associated with that case_item shall
  be executed, and the linear search shall terminate."
- 12.5.3 L17630-17633: "Unique-case and unique0-case are violated if more
  than one case_item is found to match the case_expression. The
  implementation shall issue a violation report and execute the statement
  associated with the matching case_item that appears first in the case
  statement, but not the statements associated with other matching
  case_items."
- 12.5.3 L17643-17647: "If the case is qualified as priority or unique, the
  simulator shall issue a violation report if no case_item matches. [...] If
  the case is qualified as unique0, the implementation shall not issue a
  violation report if no case_item matches."

## `value_queues.sv`: queues of strings, handles and structs

A front pop of a queue whose elements are not packed values leaves its slot
before the elements, as packed queues do (`src/sim/rt/container/queue_values.c`),
so a FIFO pops in constant time; the elements move back to the start of
their block only when the queue needs room at its end. The source uses
queues of strings, class handles and unpacked structs as FIFOs, pushes at
both ends, inserts and deletes by index, sorts, reverses and copies after
front pops, fills a bounded queue past its bound (the push beyond the bound
is discarded with a warning) and pops an emptied queue.

- 7.10.2.4 L9111: "The pop_front() method removes and returns the first
  element of the queue."
- 7.10.5 L9214-9217: "A bounded queue shall not have an element whose index
  is higher than the queue’s declared upper bound. Operations on bounded
  queues shall behave exactly as if the queue were unbounded except that if,
  after any operation that writes to a bounded queue variable, that variable
  has any elements beyond its bound, then all such out-of-bounds elements
  shall be discarded and a warning shall be issued."
