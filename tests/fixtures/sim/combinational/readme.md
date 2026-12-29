# Combinational members

`sim_combinational` runs these tracked inputs through the CLI in both
optimizer modes and checks the member table of the generated model
(`llg_comb_members`, one row per member with its function and rank). A member
is a model function, not a process. Decision T1-D15: a process that only computes stores from what it
is sensitive to is evaluated before any other pending Active process once an
input changed, in dependency order; a rank is a level of the logic, shared by
members with no path between them.
`SystemVerilog-1800-2009.txt` 4.7 L3465-3466: "One source of nondeterminism is
the fact that active events can be taken off the Active or Reactive event
region and processed in any order."; 4.9.1 L3507-3509: "A continuous
assignment statement (see 10.3) corresponds to a process, sensitive to the
source elements in the expression. When the value of the expression changes,
it causes an active update event to be added to the event region, using
current values to determine the target."

`chain.sv`: five instances of one module (shared bodies), connected against
their declaration order. A stage computes `((2 * i + 3) mod 256) ^ 1` through a
net declaration assignment calling an automatic function, an `always_comb`
with a default assignment and a continuous assignment; `r` meets the first and
the last stage again. From 0: 2, 6, 14, 30, 62; from 1: 4, 10, 22, 46, 94;
from 7: 16, 34, 70, 142, 30 (2 * 142 + 3 = 287 = 31 mod 256); 128 gives
2 * 128 mod 256 = 0, the values of 0. `r` is 62 ^ 2 = 60, 94 ^ 4 = 90,
30 ^ 16 = 14. Each input change changes the last stage and `r` once; the last
write (128 to 0) changes nothing. 9.2.2.2 L11176-11177: "The procedure is
automatically triggered once at time zero, after all initial and always
procedures have been started so that the outputs of the procedure are
consistent with the inputs."; 10.3.2 L12819-12821: "Assignments on nets or
variables shall be continuous and automatic. In other words, whenever an
operand in the right-hand expression changes value, the whole right-hand side
shall be evaluated. If the new value is different from the previous value,
then the new value shall be assigned to the left-hand side."

`eligibility.sv`: the nearest processes that are no members keep their
behaviour. Members: a net declaration assignment, `always_comb`, `always @*`,
`always_latch` and a gate (5 ranks). No members: a delayed continuous
assignment, a driver of a net with a net delay, a nonblocking assignment, a
system task call, a call of a static function (its formals and result
persist), and a continuous assignment of a program (Reactive region,
24.3.1 L43248-43249: "Statements and constructs within a program block that
are sensitive to changes (e.g., update events) on design signals are scheduled
in the Reactive region."), whose value the program prints itself. The latch
output stays x until `a` is 1 and then keeps 1.

`feedback.sv`: a cross-coupled latch of two continuous assignments
(`q = ~(r | qn)`, `qn = ~(s | q)`) and a continuous assignment whose target
is one of its operands. With `s` and `r` 0 both outputs keep x; `s` gives
`qn` 0 and then `q` 1; `r` gives `q` 0 and then `qn` 1. `both = q & qn` leaves
x once (to 0) and never changes again. `held` follows `d` while `en` is 1.

`observers.sv`: members under `$monitor`, `$strobe`, and force/release of a
variable an `always_comb` writes and of a net a continuous assignment drives.
10.6.2 L13390-13393: "When released, then if the variable is not driven by a
continuous assignment and does not currently have an active assign procedural
continuous assignment, the variable shall not immediately change value and
shall maintain its current value until the next procedural assignment to the
variable is executed."; L13397-13399: "A force procedural statement on a net
shall override all drivers of the net [...] until a release procedural
statement is executed on the net. When released, the net shall immediately be
assigned the value determined by the drivers of the net."

`start.sv`: time 0. An `initial` procedure writes the input of a continuous
assignment and of an `always_comb`. The `initial` procedure declared after it
starts before either is evaluated again and reads x: until every process has
started, a member that a start woke waits behind the starts still queued
(decisions T0-D2 and T1-D15), so a procedure that sets the run up, such as one
that annotates delays, precedes every re-evaluation. A `#0` and a later time
read the new values (`y=0 z=1`). The assignment inverts `a`: a plain copy
`assign y = a` is read at its source (decision T1-D20), so the procedure
would read 1 through it. 4.8 L3475-3486, on `assign p = q;` against `#1 q = 0; $display(p);`:
"The simulator is correct in displaying either a 1 or a 0."; 9.2.2.2
L11176-11177 (quoted above for `chain.sv`).

`finish_at_start.sv`: the first `initial` procedure writes the input of two
`always_comb` members and calls `$finish` at time 0, while the member start
and the second `initial` procedure are still queued. The run ends at once and
its final procedure prints; cleanup frees the queued processes and the member
runners without walking the queue between them (a sanitizer build read freed
processes there). 9.2.3 L11258-11259: "No remaining scheduled events shall
execute after all final procedures have executed."; L11261: "A final
procedure executes when simulation ends due to an explicit or implicit call
to $finish." The line is that of a trusted simulator.

`waiters.sv`: processes that wait on the input of members and read their
outputs. `a` is written at 2, 4 and 6 ns with blocking assignments and at 8
and 10 ns with nonblocking ones. Three procedures wait on `a` and store what
they read: the outputs of an `always_comb`, an `always @*` and an
`always_latch` procedure (one waiter is declared before the three, one after
them), and the far end of two instances that each hold a continuous
assignment and an `always_comb`, each inverting its input (a plain copy
would be read at its source, decision T1-D20, and hold no member). A member that the write woke is evaluated
before the waiters the same write woke, so both waiters read `~a` three times
(`000` while `a` is 1) and the third reads `a`, at every wake and whatever
the declaration order; before, a waiter read the old and the new values in
turn. The waiters only store, and a fourth procedure prints 1 ns later, so
the lines do not depend on the order among the three waiters. 4.7
L3465-3466 and 4.8 L3475-3486 (quoted above): the text leaves this race
open. A simulator that keeps `always_comb` and `always_latch` procedures in
one order with the other processes reads the old values of those two and of
the far end here; the decision row says why llg evaluates them first.
The suite runs the fixture a second time with statement coverage
(`--code-coverage=statement`), whose procedures count their statements: a
counter in front of the event control of `always @*` must not change the
order, and the lines are the same. In a model with the VPI catalog (`--vpi`)
a procedure is a thread (37.40), whose start, resumes and end are callbacks
(38.36.1), so its procedures stay processes and only its continuous
assignments and links are members: the waiters and the three procedures of
`tb` are then woken in the order of Active events, which alternates between
two waiters of one signal at every wake (T1-D15, "Unchanged"), and the far
end is read before the stages settle. `waiters_vpi.out` holds llg's lines for
that order; a trusted simulator prints others for the same race.

`slices.sv`: four continuous assignments from a generate loop store the
slices of `bus` (`src ^ i`) and of `raw` (`src`), each slice feeds an
instance adding `i` into a slice of the net `lanes`, and readers take one
slice (`hi`, `lo`), a nibble inside one slice (`nib`), two slices (`sum`)
and the whole net (`whole`); `always @(hi)` copies `hi`. From `00`: `bus`
`03020100`, `lanes` `06040200`, `sum` `02 + 04`; from `10`: `13121110` and
`16141210`. A source with x and z bits (`0000_1z1x`) leaves x in every bit an
x or z operand reaches, and the copy keeps z (`raw`); an all-z source makes
every computed slice x. `SystemVerilog-1800-2009.txt` Table 11-13 L14947-14960
gives `z ^ 0` as x; 11.4.3 L14585-14586: "For the arithmetic operators, if any
operand bit value is the unknown value x or the high-impedance value z, then
the entire result value shall be x." The lines are those of a trusted
simulator.

`alias_readers.sv`: two instances of a decoder whose input port is one
nibble of the net `bus`, which the port reads through an alias view; the
decoders' assignments are members like `bus = src`. From `21`: 2 and 3; from
`3f`: 16 and 4; a source with x and z bits makes both sums x (11.4.3
L14585-14586, quoted above for `slices.sv`). The lines are those of a trusted
simulator.

`self_writes.sv`: the function of a continuous assignment counts its calls in
a module variable, which the assignment therefore reads and writes, and a
second assignment reads the count. Each change of `a` calls the function
once: like a process that waits again after its writes, a member does not see
the changes its own evaluation made, while `seen` does. The lines print the
calls since the previous line, so whether an assignment runs at time 0 does
not show. 4.9.1 L3507-3509 (quoted above). The lines are those of a trusted
simulator.

`random_seeds.sv`: a continuous assignment is a static process (Annex P
L77739-77741: "Each elaborated instance of an initial procedure, always,
always_comb, always_latch, always_ff procedure, or continuous assignment
statement in SystemVerilog is a separate process. These are static
processes"), so its creation takes a value from its instance's
initialization RNG (18.14.1 L31154-31156: "When a static process is
created, its RNG is seeded with the next value from the initialization RNG
of the module instance"). The `initial` behind a member assignment and the
`initial` behind a delayed assignment (a process) of an identical instance
therefore draw the same value (decision S28-D7). The line is that of a
trusted simulator.

`release.sv`: force and release of a variable a continuous assignment drives
(`v = a & b`), of an input of members (`a`) and of a net a member drives
(`n = a | b`), each with readers behind it. While `v` is forced its readers
see the forced value; its release assigns the driver's value at once (the
line printed right after `release` shows it). The release of `a`, which no
continuous assignment drives, keeps the forced value until the next
procedural assignment; the release of `n` gives it its driver's value.
10.6.2 L13390-13393 and L13397-13399 (quoted above for `observers.sv`). The
lines are those of a trusted simulator.

`array_cells.sv`: continuous assignments into the cells of unpacked arrays,
each a member whose output is the cell it selects at a constant index: a
generate chain `s[j+1] = {s[j][6:0], s[j][7]} ^ 8'h5a` through `s[0]` and
`s[3]` of two instances, whose output ports drive `out[0]` and `out[1]`, a
72-bit cell, an `always_comb` that writes two cells of a two-state array
(`two[1]` keeps its 0), and the low half of a cell (`parts[1]`, whose high
half stays X). Each chain applies the step three times: 01 gives 8f, 80
gives 83, 33 gives 1e and 0f gives ff. `wide[1]` is `{out[0], out[1], 56'h0}`
with `in[0]` in its low byte. Waiting on `out[0]` or `out[1]` counts that
cell's changes only, so changing `in[0]` wakes the waiter on `out[0]` and the
one on `picked` (`out[sel]`, a run-time index), not the one on `out[1]`; the
unchanged write of `in[1]` at step 4 wakes none. The counters arm at 1 ns,
after the time-0 values settled. 6.5 L4653-4655: "Thus, a structure or array
can have one element assigned procedurally and another element assigned
continuously. And, elements of a structure or array can be assigned with
multiple continuous assignments, provided that each element is covered by no
more than a single continuous assignment."; 9.4.2 L11767-11769: "The
execution of a procedural statement can be synchronized with a value change
on a net or variable or the occurrence of a declared event. The value changes
on nets and variables can be used as events to trigger the execution of a
statement."; 10.3.2 L12819-12821 (quoted above for `chain.sv`). The lines are
those of a trusted simulator.

`folded.sv`: conditionals whose condition compares the parameter `DIV` (1):
a continuous assignment of `1'b1`, an `always_comb` of `count[1]`, an
`always_comb` whose default assignment stores `count` before the branch adds
1, and an `always @*` procedure of 7. With optimization the conditions fold,
and the members of the first three wait on what the branch taken reads:
`en` on nothing, `sel` on the bit of `count`, `mix` on `count`; an
evaluation after a change of `phase`, which only the branches not taken
read, would store the values they hold. The `always @*` procedure keeps
`phase`: it waits first, and its first evaluation is at the first change of
`phase` (1 ns), which prints 7 from then on. Without optimization every
member keeps `phase`; the prints are the same. 9.2.2.2.1 L11184-11186: "The
implicit sensitivity list of an always_comb includes the expansions of the
longest static prefix of each variable or select expression that is read
within the block or within any function called within the block"; 9.4.2.2
L11891-11894: "The implicit event_expression, @*, is a convenient shorthand
that eliminates these problems by adding all nets and variables that are
read by the statement (which can be a statement group) of a
procedural_timing_ control_statement to the event_expression."; 10.3.2
L12819-12821 (quoted above for `chain.sv`). The lines are those of a
trusted simulator.
