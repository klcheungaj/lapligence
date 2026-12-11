# simb-rows: writes find their rows without a lookup, same observations

Fixtures of the simb-rows task: a nonblocking shadow keeps its target's
wait-source row and reuses it while no row was created or freed since, a
member store of a combinational fanout passes the row its subscription keeps,
and filters in front of the row, clocking, binding and address indexes answer
most writes of storage nothing observes
([suite](../../../../sim_feature_completion/ki_simb_rows.rs)). Line numbers
refer to `docs/specification/SystemVerilog-1800-2009.txt`.

Every `.out` is the output of a trusted commercial simulator on the same
source, and llg prints the same lines before and after the change.

- 4.3 L3039-3040: "Every change in state of a net or variable in the system
  description being simulated is considered an update event."
- 9.4.2 L11766-11767: "The execution of a procedural statement can be
  synchronized with a value change on a net or variable".

## `shadow_rows.sv`: waiters arm and leave between shadow commits

One `always_ff` writes a register and two cells of an array by nonblocking
assignments at every rising clock edge. A waiter of the register arms after
two commits, wakes twice and leaves; a waiter of a cell arms in the middle of
the run; a third process waits on another signal once the first has left,
then on the register. Each wakes on exactly the changes made while it waits:
a commit whose target gained or lost its row since the shadow's last commit
looks the row up again.

## `observers.sv`: every observer among row churn

A signal is the clock of a concurrent assertion and of an `always` block, a
clocking block samples another, and 64 array cells each gain a waiter, lose
it at a wake, and gain a second one, so rows are created and freed between
the writes. The counts of wakes, edges and assertion passes and the sampled
clocking values show that no write misses an observer.
