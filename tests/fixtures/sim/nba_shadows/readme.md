# Static nonblocking shadows

`sim_nba_shadows` runs these tracked inputs through the CLI in both optimizer
modes and counts, in the generated model, the variables with a static
nonblocking shadow (`llg_nba_shadow_t`), the arrays with a table of them, the
assignments that update one and the assignments that still queue a record. A
variable whose every write is an untimed nonblocking assignment of one module
`always` procedure updates its shadow, and so does each cell of an array of
at most 256 cells whose every write is such an assignment of an element; the
NBA region writes the shadow's value to the variable or cell once, where the
batch's first queued update that changes it would have been written
(`src/sim/codegen/lowering/statements/nba_shadows.rs`,
`src/sim/rt/scheduler/nba_commit.c`). Every output is that of the queued
updates: each fixture prints the same with the base llg, whose every
assignment queues a record, and its expected output is the reference
simulator's except where this readme names llg's order.
`SystemVerilog-1800-2009.txt` 4.6 L3443-3444: "Nonblocking assignment updates
shall be performed in the order the statements were executed (see 10.4.2).";
10.4.2 L13170-13173: "The order of the execution of distinct nonblocking
assignments to a given variable shall be preserved. In other words, if there
is clear ordering of the execution of a set of nonblocking assignments, then
the order of the resulting updates of the destination of the nonblocking
assignments shall be the same as the ordering of the execution (see 4.6)."

`updates.sv`: two whole updates of `q` per edge (the merge of overridden
updates keeps the last, `nba_merge.rs`), constant part and bit selects of
`r`, run-time bit selects of `s`, indexed part selects of `t` and members of
the packed structure `p`, one of which reads the other's old value. The
`$display` after the updates reads the values before the edge; `$strobe`
reads the committed ones. 4.4.2.9 L3210: "$monitor, $strobe and other
similar events are scheduled in the Postponed region." The second edge's
`s[k]` with `k` 9 and the third's with `k` unknown write nothing, and
`t[i+:2]` with `i` 7 writes bit 7 only. 11.5.1 L15784-15788: "A part-select
that addresses a range of bits that are completely out of the address bounds
of the vector, packed array, packed structure, parameter or concatenation, or
a part-select that is x or z shall yield the value x when read and shall have
no effect on the data stored when written. Part-selects that are partially
out of range shall, when read, return x for the bits that are out of range
and shall, when written, only affect the bits that are in range." The
variables start at their declaration initializers, which run before the
procedures start and so leave the shadows to the procedure. 6.8 L5286-5287:
"Setting the initial value of a static variable as part of the variable
declaration (including static class members) shall occur before any initial
or always procedures are started". `sim_nba_shadows` also dumps this fixture:
the default dump records `q`'s committed value once per edge, and the
per-delta dump (`--wave-deltas`, S47-D15), which records each write and so
keeps the records, records `q`'s two values at 5 ns. With `--vpi` the model
keeps every record (an application may write or force any variable) and
prints the same.

`order.sv`: one procedure updates `a` twice, `b` and `c` once, and the array
elements `m[0]` and `m[1]` (which the initial procedure also writes) and the
variable `late` (which another procedure updates with a delay) in between;
`b`'s update reads the blocking temporary `tmp` (listed in
`fixtures/sim/lint/expected_errors.tsv`). Six waiters, declared against the
order of the writes, print the changes. llg wakes the waiters of the
variables of one batch in the order the batch first wrote them (decision
T1-D11 settles the changes at the end of the batch), and those of the array
elements after them. `a`'s second update overrides its first across the
updates and the blocking store between, so lowering drops the first
(`nba_merge.rs`, T1-D11) and the batch first writes `a` after `b`: the
waiters wake in the order `b`, `a`, `late`, `c`, as the reference simulator
orders them. 4.7 L3465-3466: "One source of nondeterminism is the fact that
active events can be taken off the Active or Reactive event region and
processed in any order."

`unchanged.sv`: for every kind of shadowed update (a whole variable of at most
64 bits, a 72-bit one, a part select, a cell of an array with another cell
updated between, a part of a cell, a 72-bit cell), for a variable updated in
two turns of its procedure before the NBA region, for two such changes in the
reverse order of their unchanged first updates and for a variable holding x,
the first update of the batch leaves the target as it is and a later one
changes it, with other updates issued between. The unchanged update is no
update event and takes no place in the batch: the target is first written at
the update that changes it, so the waiters of the targets updated between run
first (decision T1-D18). The enable of the later updates is set at run time.
The model with the VPI catalog, which queues a record per update, prints the
same. The reference simulator prints the same values; lines 1-4 and 15-19 of
`unchanged.out` are llg's order: that simulator commits a whole variable that
one process turn updates twice where the turn first updated it (4.7
L3465-3466 above), and a part select or a turn of its own at its own update. 4.3
L3039-3040: "Every change in state of a net or variable in the system
description being simulated is considered an update event."; 4.9.4
L3536-3537: "A nonblocking assignment statement (see 10.4.2) always computes
the updated value and schedules the update as an NBA update event".

`readers.sv`: two procedures swap `x` and `y` through nonblocking updates, a
third shifts `x ^ y` through `p0`, `p1` and `p2`, and a fourth accumulates
`p2` into `acc`. Each reads the other procedures' targets before the edge's
commit, whichever runs first. 4.4.2.4 L3163-3164: "If events are being
executed in the active region set, a nonblocking assignment creates an event
in the NBA region scheduled for the current or a later simulation time."

`sampled.sv`: `cnt` counts every edge, `slow` toggles on odd counts and
clocks `slow_cnt`; an assertion and a cover on `$rose`, an assertion with
`$past`, an assertion clocked by `slow` and a cover on `$fell(slow)`, and a
procedural `$sampled`. Assertions read the values before the edge's commit.
16.9.3 L22669-22670: "The $sampled function returns the value of the
expression sampled in the Preponed region of the simulation time step in which
the function is called."; 16.5.1 L21447: "All variables in a concurrent
assertion use the value sampled in the Preponed region of a time slot".
These variables keep their shadows: the model copies a value-only sampled
registration at the start of each time step and does nothing at a write.

`excluded.sv`: variables that keep their records, each updated by the same
clocked procedure as the shadowed control `plain`: one `$monitor` reports
(it marks the report at each write), one is a clocking block input (its
sampled history is recorded at each write), and the others have one more
writer: a blocking assignment, a nonblocking assignment of a second
procedure, of a fork branch or of a task, a delayed or an event-controlled
nonblocking assignment, a `force`, and a `ref` actual of a task.

`elements.sv`: arrays whose cells keep shadows: `m[0]` updated by constant
and run-time indices in one edge (the last update wins), an element read
before the commit, run-time indices out of range or unknown, which write
nothing, bit, part and indexed part selects of elements (one partly out of
range), a two-dimensional array, wide elements (72 bits) and a two-state
array from index 1. The `$display` reads the cells before the edge; the
`$strobe` reads the committed ones. 7.4.6 L8235-8237: "If an index expression
is out of the address bounds or if any bit in the address is X or Z, then the
index shall be invalid. The result of reading from an array with an invalid
index shall return the default uninitialized value for the array element
type. Writing to an array with an invalid index shall perform no operation."
`sim_nba_shadows` also dumps this fixture: the default dump
records `m[0]`'s committed value once per edge, and the per-delta dump keeps
the records and records both of its values at 5 ns. With `--vpi` every
element update queues its record and the model prints the same.

`element_order.sv`: one procedure updates the cells of `m` (shadows), of `n`
(which the initial procedure also writes, so its updates queue records) and
the variables `a` and `b`; `m[1]` is updated first and again through a
run-time index after `m[0]`. Eight waiters, declared against the order of the
writes, two of them on `m[1]`, print the changes. llg wakes the waiters of
the variables in the order the batch first wrote them, then those of the
array cells in that order, the cell shadows committed where their first
records were; the two waiters of `m[1]` change places at each wake
(decision T1-D15, which leaves two waiters of one signal that are no
combinational members unordered). The reference simulator prints the same
values in another order: lines 3-4, 8-11 and 15-18 of `element_order.out`
are llg's order (4.7 L3465-3466 above).

`element_sampled.sv`: a cover on `$rose` of an element bit, an assertion with
`$past` of an element, a cover on `$stable` of an element selected by a
run-time index, and procedural `$sampled` reads of elements. Assertions read
the cells sampled before the edge's commit (16.5.1 L21447 above); the array
keeps its Preponed image of the cells, which follows the writes of the
shadows.

`element_excluded.sv`: arrays that keep their records, each updated by the
same clocked procedure as the shadowed control `plain`: one `$monitor`
reports, one has 257 cells, more than a table holds, and the others have one
more writer: a blocking element assignment, a nonblocking element
assignment of a second procedure, a whole-array nonblocking assignment, a
delayed nonblocking element assignment, a `force` of an element, a
whole-array `output` actual of a task and an element `ref` actual of a task.

`narrow_words.sv`: one clocked procedure updates variables of 1, 8 (signed),
32, 33, 63 (signed) and 64 bits, whose changing updates store the value's two
words into the shadow (`llg_nba_shadow_update_v`), a 65-bit variable, which
takes the descriptor path, and the cells of a four-cell array. Mode 0 changes
every variable (the first of `b1`'s two whole updates merges); mode 1 changes
each one under a run-time enable and sets it back in the same edge, so the
batch commits the value the variable had; mode 2 writes X and Z bits and the
most negative signed values; mode 3 writes known values, the cells through a
loop index, twice. `$strobe` prints the committed values of every edge,
including `sum`, a continuous assignment of two of them, and one waiter per
variable counts its update events outside mode 1. 4.3 L3039-3040: "Every
change in state of a net or variable in the system description being
simulated is considered an update event."; 4.9.4 L3536-3538: "A nonblocking
assignment statement (see 10.4.2) always computes the updated value and
schedules the update as an NBA update event, either in the current time step
if the delay is zero or as a future event if the delay is nonzero." The
counts skip mode 1 because the reference simulator performs both updates of
such an edge, and a waiter may see the first (4.7 L3465-3466 above); llg
settles the batch at its check (T1-D11) and commits the shadow's last value
once, which leaves the variable as it was. The expected output is the
reference simulator's; with `--vpi` every update queues its record and the
model prints the same.

`cells.sv`: cells of one array that different procedures update, each at a
constant index, keep shadows of their own: the three stages of a generate
loop in each of three instances of `stage` (one shared body), and
`pair[0]` and `pair[1]` of two procedures of the testbench. Each array's
table holds only those cells (`pipe[0]` is stored by a combinational
procedure and keeps its ordinary store), at entries generation finds from
the constant index. `mixed`, which a procedure also updates at a run-time
index, keeps its records. Readers: a continuous assignment of the last
stage, one at a run-time index (`pipe[sel]`), a waiter on `u0.pipe[2]`, a
whole-array copy and whole-array comparisons, which are unknown while a
stage holds x. 7.4.3 L8095: "Equality operations on the array or slice of
the array, e.g., A==B, A[i:j] != B[i:j]"; 7.6 L8436-8437: "Assignment shall
be done by assigning each element of the source array to the corresponding
element of the target array."; 11.4.5 L14794-14795: "For the logical
equality and logical inequality operators (== and !=), if, due to unknown or
high-impedance bits in the operands, the relation is ambiguous, then the
result shall be a 1-bit unknown value (x)." The inputs change between the
edges. The model with the VPI catalog queues a record per update and prints
the same, and both dump the same committed cells. Its expected output is the
reference simulator's.
