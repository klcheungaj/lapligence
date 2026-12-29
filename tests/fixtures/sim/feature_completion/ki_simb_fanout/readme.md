# simb-fanout: member reader walks and plain net parts, same observations

Fixtures of the simb-fanout task: the combinational members that read a
storage are marked from a per-rank ring and a fanout that carries its first
reader (`src/sim/rt/scheduler/combinational.c`, "Members"), and a driver's
store of bits at a known position inside a plain net group applies no window
(`llg_net_store_in_v`, `llg_net_store_in`); every reader, waiter and
value-change callback sees what it saw before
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
- 10.3.2 L12823-12824: "Nets can be driven by multiple continuous
  assignments or by a mixture of primitive outputs, module outputs, and
  continuous assignments."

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

## `net_parts.sv`: a net driven in two constant parts

`n[7:0]` and `n[15:8]` have one continuous assignment each; readers take
the whole net, one part and bits across both parts. Rewriting a part with
its value wakes no reader; a change of one part wakes only the readers of
its bits.

## `net_slices.sv`: parts and bits driven by generate iterations

Each iteration of a loop generate construct drives a 4-bit indexed part of
`p` and one bit of `q`, at positions the genvar fixes (the iterations share
one body in llg, with the position per instance).

- 27.4 L46110: "A loop generate construct permits a generate block to
  be instantiated multiple times".

## `net_resolved.sv`: nets with several drivers on some bits

`w[3:0]` has two drivers that take turns at high impedance and `c[1:0]` two
drivers that conflict; their other bits have one driver each. Those nets
keep their resolution.

- 6.6.1 L4771-4772: "Logical conflicts from multiple sources of the same
  strength on a wire or a tri net result in x (unknown) values."
