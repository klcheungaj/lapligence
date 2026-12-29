# simb-copy-forward: copies read at their source

A continuous assignment of a module instance whose value is a read of another
storage, a constant select of one or a constant cell of an array (a copy)
has no process and no storage when only the instance's own processes read
its target by value: they read the copy's source instead (decision T1-D20,
[lowering](../../../../../src/sim/codegen/lowering/readme.md)). These sources
check which copies are forwarded and that every output stays that of the
copies evaluated one by one. Every `.out` is the output of an
industry-standard simulator on the same source. Sources run through the
public CLI in both optimizer modes and with `--vpi`, which keeps every copy
([suite](../../../../sim_feature_completion/ki_simb_copy.rs)). Line numbers
refer to `docs/specification/SystemVerilog-1800-2009.txt`.

- `chain.sv`: each lane of a generate loop decodes its register through a
  chain of copies (a whole copy, a net declaration assignment, a constant
  select, a sign extension into a signed variable and a two-state copy);
  the registers take x and z.
- `cells.sv`: the cells of one net array, each a copy of a lane's register,
  read at constant indices, one through a chain of two copies; the cells of
  a second array are also read at a run-time index and keep their copies.
- `cell_parts.sv`: bit ranges of constant cells of net arrays. A copy the
  testbench reads waits on part of a forwarded cell, so its sensitivity
  moves to the cell's source; `always @*` and an event control wait on parts
  of cells in their bodies, which keeps those cells' copies; `always_comb`
  and a chain of copies read parts of cells; the source takes x and z.
- `forced.sv`: the testbench forces and releases a copy, which keeps its
  process; a copy of it reads it, and a copy nothing forces is forwarded.
- `observers.sv`: `$monitor`, a hierarchical name, a function, a concurrent
  assertion, `$sampled`, `$strobe`, an edge and a level wait each observe a
  copy, which is kept; a plain copy beside them is forwarded.

Clauses:

- 10.3.2 L12819-12821: "whenever an operand in the right-hand expression
  changes value, the whole right-hand side shall be evaluated. If the new
  value is different from the previous value, then the new value shall be
  assigned to the left-hand side."
- 4.9.1 L3507-3509: "A continuous assignment statement (see 10.3)
  corresponds to a process, sensitive to the source elements in the
  expression. When the value of the expression changes, it causes an active
  update event to be added to the event region, using current values to
  determine the target."
- 4.7 L3465-3466: "active events can be taken off the Active or Reactive
  event region and processed in any order"
