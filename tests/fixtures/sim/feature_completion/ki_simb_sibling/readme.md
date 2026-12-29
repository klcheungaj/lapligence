# simb-sibling-vectors: iterations of a generate loop evaluated together

The iterations of one continuous assignment of a generate loop inside one
module instance that read the same sources and store parts of one target
form one group with the intermediates only they read (decision T1-D19,
[execution](../../../../../src/sim/execution/readme.md)): its root computes
every iteration and stores contiguous parts of the target at once. These
sources check which iterations form a group and that every output stays that
of the iterations evaluated one by one. Every `.out` is the output of an
industry-standard simulator on the same source. Sources run through the
public CLI in both optimizer modes, `lanes.sv` and `reduce.sv` also with
`--vpi`, which has no groups
([suite](../../../../sim_feature_completion/ki_simb_sibling.rs)). Line
numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

- `lanes.sv`: lanes of two instances, each decoding a code through a wire of
  its own and driving one bit of one net and nine bits of another; inputs
  start as x, change in some lanes, in all, and to x and z. The wires are
  copies, read at their source (decision T1-D20), so each statement that
  stores a target forms a group of its own.
- `reduce.sv`: a reduction tree whose levels are generate loops of pairs
  read through wires of their own, an odd element passing through.
- `sparse.sv`: iterations reading a register of their own (no group) and
  iterations reading one shared vector (one group); a waiter on one bit of
  each counts only that bit's changes.
- `bound.sv`: a loop of 300 one-bit iterations (two groups at the bound) and
  a loop whose two conditional branches drive two vectors (a group each).

Clauses:

- 27.4 L46110-46111: "A loop generate construct permits a generate block to
  be instantiated multiple times using syntax that is similar to a for loop
  statement."
- 10.3.2 L12819-12821: "whenever an operand in the right-hand expression
  changes value, the whole right-hand side shall be evaluated. If the new
  value is different from the previous value, then the new value shall be
  assigned to the left-hand side."
- 4.7 L3465-3466: "active events can be taken off the Active or Reactive
  event region and processed in any order"
