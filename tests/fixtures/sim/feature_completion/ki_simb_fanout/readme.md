# simb-fanout: member reader walks, same observations

Fixtures of the simb-fanout task: the combinational members that read a
storage are marked from a per-rank ring and a fanout that carries its first
reader (`src/sim/rt/scheduler/combinational.c`, "Members"); every reader,
waiter and value-change callback sees what it saw before
([suite](../../../../sim_feature_completion/ki_simb_fanout.rs)).
Line numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

Every `.out` is the output of a trusted commercial simulator on the same
source, and llg prints the same lines. The sources count wakes from time 1:
declaration initializers and time-0 assignments wake no process in llg and
may in that simulator.

- 4.3 L3039-3040: "Every change in state of a net or variable in the system
  description being simulated is considered an update event."
- 4.9.1 L3507-3508: a continuous assignment "corresponds to a process,
  sensitive to the source elements in the expression".
- 10.3.2 L12819-12821: "whenever an operand in the right-hand expression
  changes value, the whole right-hand side shall be evaluated. If the new
  value is different from the previous value, then the new value shall be
  assigned to the left-hand side."

## `reader_vpi.sv` and `reader_vpi.c`: a callback beside static readers

Built with `--vpi`, the C file as a static archive (`--dpi-lib`) and
`--define-system-task 'task $watch_s()'`. `s` is read whole, by its low bits
and through another assignment's output by continuous assignments, each
waited on by a counting process; `$watch_s`, called between two writes of
one turn, registers a `cbValueChange` callback on `tb.s`. The callback runs
once for that turn, with the last value, and once for each later turn that
changes `s`; a write of the same value and a change undone within a turn
wake no reader. The reference simulator ran the same C file with `$watch_s`
declared in its table of user tasks instead of `vlog_startup_routines`.

- 38.36.1 L64642: `cbValueChange` is called "After value change on some
  variables".
