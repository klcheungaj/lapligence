# simb-cells: array cells without change markers, same observations

Fixtures of the simb-cells task: a reader of an unpacked array cell at a
constant index waits on the cell itself, and only an array that something
reads as a whole (a run-time index, a whole-array read) keeps a contents
marker ([suite](../../../../sim_feature_completion/ki_simb_cells.rs)). Line
numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

Every `.out` is the output of a trusted commercial simulator on the same
source, and llg prints the same lines before and after the change. The
sources count wakes and print from time 1: declaration initializers wake no
process in llg and do in that simulator.

- 4.3 L3039-3040: "Every change in state of a net or variable in the system
  description being simulated is considered an update event."
- 4.9.1 L3507-3508: a continuous assignment is "sensitive to the source
  elements in the expression".
- 9.4.2 L11766-11767: "The execution of a procedural statement can be
  synchronized with a value change on a net or variable".

## `cell_readers.sv`: every reader, every kind of write

Five arrays of four cells. `xs` is written by nonblocking stores and read
only at constant indices: by a continuous assignment, `always_comb`,
`@(xs[2])`, `wait (xs[1] == 3)`, two concurrent assertions (`$past`, and a
failure printed with `$sampled`), `$rose` of a bit of a cell and
`$monitor`, so it has no change marker at all. `ws` is written by
element-shadowed nonblocking stores (one `always_ff`), `ys` by nonblocking
stores of two processes, `zs` by blocking stores and a task through a `ref`
argument (at a constant and at a run-time index), `fs` by blocking stores,
`force` of a constant and of another array's cell, and `release`; each of
them is read at a constant index and at the run-time index `rd`, which moves
twice, so each keeps its contents marker. A `$strobe` at each falling clock
edge prints every cell, every reader and how often each waiter woke.

- 10.6.2 L13371-13372: force and release "have a similar effect to the
  assign-deassign pair, but a force can be applied to nets as well as to
  variables."

## `cell_vpi.sv` and `cell_vpi.c`: a VPI callback and puts on cells

Built with `--vpi` and the C file as a static archive (`--dpi-lib`). A
`cbValueChange` callback on `tb.xs[2]` (taken with `vpi_handle_by_index`)
reports each change of the element-shadowed cell; delayed `vpiNoDelay` puts
into `tb.zs[3]`, `tb.zs[1]` and `tb.zs[2]` wake the reader of the constant
cell `zs[3]` and the continuous assignment of `zs[rd]` while `rd` selects the
written cell, and nothing else.

- 38.36.1 L64642: `cbValueChange` is called "After value change on some
  variables".
- 38.34 L64184: with `vpiNoDelay` "The object shall be set to the passed value
  with no delay."

## `late_marker.sv`: a contents reader after an unchanged cell

`xs[0]` and `xs[1]` are waited on by name, so their waiters wake after those
of other storage, and `xs` is also read at the run-time index `i == 1`. One
turn writes `xs[0]` and restores it, then writes `xs[1]`: the reader of
`xs[i]` wakes once, as the reader of `xs[1]` does. The waiter of `xs[0]`
prints nothing, since llg folds a change undone in the same turn
([T1-D11](../../../../../docs/lrm_decisions.md#changes-that-return-to-the-old-value-fin-001-follow-up)).

## `late_vpi.sv` and `late_vpi.c`: callbacks on a cell in write order

Built with `--vpi` and the C file as a static archive. `cbValueChange`
callbacks on `tb.xs[2]`, `tb.v` and `tb.w`; a process waits on `xs[1]` by
name, so the waiters of `xs`'s cells wake after those of other storage. One
turn writes `xs[2]`, `v` and `w`, a later one `xs[2]` and `w`: the callbacks
run in the order of the writes.

- 38.36.1 L64642: `cbValueChange` is called "After value change on some
  variables".
