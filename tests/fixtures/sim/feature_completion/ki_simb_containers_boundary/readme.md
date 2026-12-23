# simb-containers-boundary: containers at subroutine, object and nesting boundaries

Reduced cases of the container forms that rejected at a subroutine, object or
nesting boundary, run by
`tests/sim_feature_completion/ki_simb_containers_boundary.rs`. Every `.out` is
the output of an industry-standard simulator for the fixture of the same name,
unless its section names an equivalent form instead. Each fixture failed
before its change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

## 1. Container `ref` formals in `fork`-`join` branches (`fork_ref_containers`)

A `fork`-`join` branch that named a queue, dynamic or associative `ref`
formal of its task stopped C generation ("container used before its lexical
declaration"). A branch now takes the formal's address like any other `ref`
formal's descriptor and binds the caller's container through it, also in a
nested fork and when it passes the formal on; a wait on the formal in one
branch wakes on another branch's change.

9.3.2 (L11426): "join The parent process blocks until all the processes
spawned by this fork complete."

9.3.2 (L11481-11484): "Within a fork-join_any or fork-join_none block, it
shall be illegal to refer to formal arguments passed by reference other than
in the initialization value expressions of variables declared in a
block_item_declaration of the fork."

13.5.2 (L19138-19141): "When the argument is passed by reference, both the
caller and the subroutine share the same representation of the argument;
therefore, any changes made to the argument, within either the caller or the
subroutine, shall be visible to each other. The semantics of assignments to
variables passed by reference is that changes are seen outside the subroutine
immediately (before the subroutine returns)."

