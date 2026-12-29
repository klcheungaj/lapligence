# simb-change-narrow: narrow change records, same observations

Fixtures of the simb-change-narrow task: the change record of a packed
storage of at most 64 bits whose row needs only the value before, a cursor
and a serial is kept by the row (`src/sim/rt/scheduler/dependencies.c`,
"Narrow records"); every waiter, member and consumer of the check sees what
a full record gives it ([suite](../../../../sim_feature_completion/ki_simb_change_narrow.rs)).
Line numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

Every `.out` is the output of a trusted commercial simulator on the same
source, and llg prints the same lines. The sources count wakes from time 1:
declaration initializers and time-0 assignments wake no process in llg and
may in that simulator.

- 4.3 L3039-3040: "Every change in state of a net or variable in the system
  description being simulated is considered an update event."
- 4.9.1 L3507-3508: a continuous assignment "corresponds to a process,
  sensitive to the source elements in the expression".
- 9.4.2 L11772-11773: "A negedge shall be detected on the transition from 1
  to x, z, or 0, and from x or z to 0"; "A posedge shall be detected on the
  transition from 0 to x, z, or 1, and from x or z to 1".

## `narrow_edges.sv`: two changes in one step, a change undone in a turn

- An edge-waited byte `s` set to 1 by one process and back to 0 by a process
  that the posedge woke, in the same time step: each edge wakes its waiter
  once.
- `l` goes 0, x, 1 in one turn: one posedge, no negedge.
- `s2`, read only by a continuous assignment, changes and changes back in one
  turn: the assignment's output and its waiter do not change.
- `s3` changes twice in one turn: its waiter and its member's waiter wake
  once each, with the last value.
- `w`, a member's one-bit output (`v[0] & clk`), and the clock with a
  clocked counter: every posedge of `w` is seen.

## `narrow_vpi.sv` and `narrow_vpi.c`: a value-change callback added later

Built with `--vpi`, the C file as a static archive (`--dpi-lib`) and
`--define-system-task 'task $watch_s()'`. `s` is
read by a continuous assignment; `$watch_s`, called between two writes of
one turn, registers a `cbValueChange` callback on `tb.s`. The callback runs
once for that turn, with the last value, and once for each later turn that
changes `s`. The reference simulator ran the same C file with `$watch_s`
declared in its table of user tasks instead of `vlog_startup_routines`.

- 38.36.1 L64642: `cbValueChange` is called "After value change on some
  variables".
