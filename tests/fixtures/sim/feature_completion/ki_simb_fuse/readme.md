# simb-fuse: combinational logic evaluated in groups

A combinational member (decision T1-D15) whose one output only members of
its own module instance read, and that nothing else can observe, is an
intermediate: it joins the group of its readers, and the group's root
computes it once the time-0 hold is over (decision T1-D17,
[execution](../../../../../src/sim/execution/readme.md)). These sources
check which intermediates join a group, that every output stays that of the
members evaluated one by one, and the order of waiters behind groups.
`pairs.out`, `groups.out`, `nets.out`, `cells.out` and `observers.out` are
the output of an industry-standard simulator on the same source; `order.out` and
`time_zero.out` are llg's (see below). Positive sources run through the
public CLI in both optimizer modes; `pairs.sv`, `groups.sv`, `nets.sv`,
`cells.sv` and `time_zero.sv` also with `--vpi`, which has no groups
([suite](../../../../sim_feature_completion/ki_simb_fuse.rs)). Line numbers
refer to `docs/specification/SystemVerilog-1800-2009.txt`.

## `pairs.sv`: intermediates of several shapes

A module instantiated twice and once with 72 bits, generate iterations, two
intermediates read by one assignment, a part select of an intermediate, an
`always_comb` reader, two outputs of one level of the logic, an
intermediate read by an assignment declared before it, and net
intermediates join groups. An intermediate wider than its source, a signed
one and a two-state one (whose reader sees x and z bits as 0) are copies,
read at their source (decision T1-D20). Kept: an intermediate read by the
logic of two outputs. Inputs start as x, change one at a time, together,
back and forth within one process turn, and to x and z.

- 10.3.2 L12819-12821: "Assignments on nets or variables shall be continuous
  and automatic. In other words, whenever an operand in the right-hand
  expression changes value, the whole right-hand side shall be evaluated. If
  the new value is different from the previous value, then the new value
  shall be assigned to the left-hand side."
- 10.7 L13437: "The size of the left-hand side of an assignment forms the
  context for the right-hand expression."

## `groups.sv`: chains and trees

A tree whose intermediate is read twice (computed once into a local), a
two-state and a signed intermediate each read more than once, a chain of 19
intermediates (more than one group holds: two groups), and a 100-bit
intermediate of an `always_comb` root. Kept: an intermediate read by the
logic of two outputs, one read by an `always @*` procedure, one an
`always @*` procedure computes (it waits for its input's first change), one
a second assignment drives too, and one behind `assign #1`.

- 9.2.2.2.2 L11199-11200: "always_comb automatically executes once at time
  zero, whereas always @* waits until a change occurs on a signal in the
  inferred sensitivity list."
- 10.3.2 L12819-12821, as above.

## `nets.sv`: nets that resolve

A plain wire joins the group of its reader. A `tri0`, a `tri1`, a `wand`, a
`wor` and a net driven with strengths keep their own evaluation, so their
readers see the resolved value; each input drives z on one of its values,
which only the resolving net types change.

- 6.6.5 L5054-5056: "A tri0 net is equivalent to a wire net with a
  continuous 0 value of pull strength driving it. A tri1 net is equivalent
  to a wire net with a continuous 1 value of pull strength driving it."
- 6.6.3 L4803: "Wired nets are of type wor, wand, trior, and triand and are
  used to model wired logic configurations."

## `cells.sv`: net-array cells

A wire that is one cell of a net array keeps its value in the cell, and
readers reach it through the array (element reads with constant indices) as
well as by name (an output port connected to the cell that the child reads
back). The storage walk does not attribute element reads to the cell, so a
member that writes a cell is kept: a group would leave the cell at its
last value alone while readers through the array still read it. The cells
of a register cascade and of a cell read by name and through its array
follow their inputs; only the plain wire `u` joins the group of the cell
assignment that reads it.

- 10.3.2 L12819-12821, as above.

## `time_zero.sv`: time 0

`initial` procedures declared before and after the groups write their
inputs and read their outputs in time slot 0, before and after `#0`, and
waiters see the outputs change. Every member evaluates alone until the first
Active queue of the run is empty, so the output is the same with and without
groups (`--vpi`). An industry-standard simulator evaluates a continuous
assignment at the write of its input, so its first two lines show `y`
already settled; T1-D15 documents that time-0 difference.

## `observers.sv`: intermediates something else observes

Eight instances of one module; the intermediate of each but `ctl` is observed
by `$monitor`, a hierarchical reference waited on, `force` and `release`, a
concurrent assertion, `$rose`, a `wait`, or an output port connected to part
of a wider net. Only `ctl`'s is absorbed, and each observer sees the
intermediate change as before.

- 4.4.2.9 L3210: "$monitor, $strobe and other similar events are scheduled
  in the Postponed region."
- 10.6.2 L13386-13387: "A force statement to a variable shall override a
  procedural assignment, continuous assignment or an assign procedural
  continuous assignment to the variable until a release procedural statement
  is executed on the variable."

## `order.sv`: two groups of one level

`y` and `w` each root a group, and `w` also reads `z` directly; processes
wait on each while the inputs change in both orders. A group is woken at the
first write of an input of any of its members (T1-D17), so the waiters run
in the order of the inputs' writes after time 0. An industry-standard
simulator prints the same from time 1 on, and also shows `w`'s intermediate
value at time 5, which T1-D15 settles away; at time 0 llg keeps the order of
the members evaluated one by one (`w` first).

- 4.7 L3465-3466: "One source of nondeterminism is the fact that active
  events can be taken off the Active or Reactive event region and processed
  in any order."
