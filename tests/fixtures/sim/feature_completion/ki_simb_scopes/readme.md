# simb-scopes: value scopes only where an owner can register

Generated code registers a value owner (a heap cell, a native object, a frame
cell's scope node) only where something has to be released
([storage](../../../../../src/sim/emit_c/storage.md#storage-references-and-publication)),
and takes a value-scope mark only in a region that registers one
([evaluation](../../../../../src/sim/emit_c/evaluation.md#value-scope-regions)).
These sources run every exit path around such owners and around the cells
that no longer register. Every `.out` file is the output of an
industry-standard simulator on the same source. Positive sources run through
the public CLI in both optimizer modes, with and without `--vpi`
([suite](../../../../sim_feature_completion/ki_simb_scopes.rs)). Line numbers
refer to `docs/specification/SystemVerilog-1800-2009.txt`.

## `cell_exits.sv`: cells that own nothing beside cells that do

A packed local of at most 64 bits and a real local in a proven frame cell own
no memory, so they register no scope node; wider packed locals keep theirs.
The task `cells` keeps narrow, real and 70- and 100-bit locals across a delay
in every iteration of a loop left by `break`, `continue` and an early
`return`, and is called three times on one frame layout; `stopper` leaves a
loop by disabling the enclosing named block; a fork branch holding a narrow
and an 81-bit local is killed by `disable fork` while suspended; the last
block holds a 128-bit local when `$finish` runs.

- 6.21 L6901-6902: "Variables declared in an automatic task, function, or
  block are local in scope, default to the lifetime of the call or block and
  are initialized on each entry to the call or block".
- 9.6.2 L12387-12389: "The disable statement shall terminate the activity of
  a task or a named block. Execution shall resume at the statement following
  the block or following the task-enabling statement."
- 9.6.3 L12548: "The disable fork statement terminates all active
  descendants (subprocesses) of the calling process."

## `region_exits.sv`: owners in regions left early

Strings, wide locals, class handles, string arguments and results and a
queue element passed by `ref` are owners; the regions that hold them keep
their marks and every other region takes none. `join_upto` leaves a loop
body holding a string and a 100-bit local by `break`, `continue` and an early
`return`; `find_first` returns from a loop body that owns nothing inside a
function whose outer region owns a string; `waits` suspends in nested blocks
owning a string and a 128-bit local and leaves them by disabling the outer
named block; a loop calls functions with string arguments and string results
in its conditions and leaves by `break` and `continue`; `bump` takes queue
elements by `ref` in a loop left by `break`; `build` keeps class handles
across delays in a loop left by `break`; a fork branch holding a string and
an 81-bit local is killed by `disable fork` while suspended; `$finish` runs
while the last block holds a string result.

- 12.8 L18313-18316: "break // break out of loop, as in C", "continue //
  skip to end of loop, as in C", "return expression // exit from a
  function"; L18328-18329: "The continue statement jumps to the end of the
  loop and executes the loop control if present. The break statement jumps
  out of the loop."
- 13.5.2 L19103-19104: "Arguments passed by reference are not copied into
  the subroutine area, rather, a reference to the original argument is
  passed to the subroutine."

## `temporaries.sv`: wide temporaries outside the address index

A frame's evaluator temporaries come from
`llg_value_scope_begin_temporaries`
([evaluation](../../../../../src/sim/emit_c/evaluation.md)): no index entry,
no forget at release. Every temporary here is wider than 64 bits, so its
payload is heap-owned. `mix` returns from inside a loop, `deep` recurses six
levels deep, `pick` leaves a `foreach` by `break`; `stepper` takes a wide
argument expression, suspends at every clock and returns early from a block;
`waiter` waits on a wide condition re-evaluated at every change, while a
second branch waiting on a condition that never holds is killed by `disable
fork`; an always block feeds wide NBAs with and without an intra-assignment
delay; a concurrent assertion evaluates wide sums and a `$past` of one at
every clock; `$finish` runs right after a wide `$display` argument.

- 9.4.5 L12122-12123: "An intra-assignment delay or event control shall
  delay the assignment of the new value to the left-hand side, but the
  right-hand expression shall be evaluated before the delay".
- 9.4.3 L12032-12033: "The wait statement shall evaluate a condition; and, if
  it is false, the procedural statements following the wait statement shall
  remain blocked until that condition becomes true".
