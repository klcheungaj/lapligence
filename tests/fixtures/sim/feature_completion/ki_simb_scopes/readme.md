# simb-scopes: value scopes only where an owner can register

Generated code registers a value owner (a heap cell, a native object, a frame
cell's scope node) only where something has to be released
([storage](../../../../../src/sim/emit_c/storage.md#storage-references-and-publication)).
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
