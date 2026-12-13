# simb-fuse: intermediates absorbed into their only reader

A combinational member (decision T1-D15) whose one output only one other
member of the same module instance reads, and that nothing else can observe,
is absorbed into that reader: the reader computes the intermediate itself,
and the absorbed member, at its own place in the evaluation order, only
queues the reader once the reader has started
([execution](../../../../../src/sim/execution/readme.md)).
These sources check which intermediates are absorbed and that every output
and every waiter's order stay those of the unfused model. `pairs.out` and
`observers.out` are the output of an industry-standard simulator on the same
source; `order.out` is llg's order (see below). Positive sources run through
the public CLI in both optimizer modes; `pairs.sv` also with `--vpi`, which
absorbs nothing ([suite](../../../../sim_feature_completion/ki_simb_fuse.rs)).
Line numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

## `pairs.sv`: intermediates of several shapes

A module instantiated twice and once with 72 bits, generate iterations, an
intermediate wider than its source, a signed one and a two-state one (whose
reader sees x and z bits as 0), a part select of an intermediate, an
`always_comb` reader, two outputs of one level of the logic and a net
intermediate are absorbed. Kept: an intermediate with two readers, one read
by an assignment declared before it, and two intermediates read by one
assignment, or one read with another assignment's result (that result's
store could queue the reader later than the absorbed member would). Inputs
start as x, change one at a time, together, back and forth within one
process turn, and to x and z.

- 10.3.2 L12819-12821: "Assignments on nets or variables shall be continuous
  and automatic. In other words, whenever an operand in the right-hand
  expression changes value, the whole right-hand side shall be evaluated. If
  the new value is different from the previous value, then the new value
  shall be assigned to the left-hand side."
- 10.7 L13437: "The size of the left-hand side of an assignment forms the
  context for the right-hand expression."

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

## `order.sv`: two outputs of one level of the logic

`y` goes through an intermediate only `y`'s assignment reads, `w` does not;
processes wait on each while the inputs change in both orders. llg evaluates
the members of one level in the order they were woken, and the absorbed
member queues `y`'s evaluation where the intermediate's change did, so the
waiters run in the order of the unfused model. The order is llg's (T1-D15):
the text leaves the order of Active events open, and an industry-standard
simulator evaluates each assignment as its input is written, so it prints
`y` before `w` at times 0 and 1 and also shows `w`'s intermediate value at
time 5, which T1-D15 settles away.

- 4.7 L3465-3466: "One source of nondeterminism is the fact that active
  events can be taken off the Active or Reactive event region and processed
  in any order."
