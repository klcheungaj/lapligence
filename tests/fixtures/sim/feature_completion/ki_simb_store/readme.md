# simb-store: cheaper stores and publications, same observations

Fixtures of the simb-store task: each source runs through the public CLI in
both optimizer modes ([suite](../../../../sim_feature_completion/ki_simb_store.rs)).
Line numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

## `nba_unchanged_first.sv`: shadowed updates that leave the target as it is

A nonblocking update of a shadowed variable, vector part or array cell that
leaves the target as it is holds nothing and takes no place in its batch;
when a later update of the same batch changes the target, the change commits
at that later update, after the updates issued in between, so their waiters
run first (decision T1-D18; before it, the change took the position of the
unchanged first update). The source covers an unchanged first update followed
by a change (whole variable, a part of a vector and an array cell), a change
undone by a later update, two late changes in the reverse order of their
first updates, and a process that runs twice in one time step with an NBA
region in between.

`nba_unchanged_first.out` is llg's output, the same in both optimizer modes.
A trusted commercial simulator prints the same lines at each time after time
0, where it also prints the initial values; it orders some of them
differently within a time step, which the standard leaves open (the order in
which processes sensitive to the updates run): it commits a whole variable,
or an array cell with another variable updated between, that one process
turn updates twice where that turn first updated it (decision T1-D18).

- 4.3 L3039-3040: "Every change in state of a net or variable in the system
  description being simulated is considered an update event."
- 4.3 L3042-3043: "When an update event is executed, all the processes that
  are sensitive to that event are considered for evaluation in an arbitrary
  order."
- 4.6 L3444: "Nonblocking assignment updates shall be performed in the order
  the statements were executed".
- 4.7 L3463-3464: "active events can be taken off the Active or Reactive event
  region and processed in any order."
