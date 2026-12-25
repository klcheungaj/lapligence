# simb-containers-boundary: containers at subroutine, object and nesting boundaries

Reduced cases of the container forms that rejected at a subroutine, object or
nesting boundary, run by
`tests/sim_feature_completion/ki_simb_containers_boundary.rs`. Every `.out` is
the output of an industry-standard simulator for the fixture of the same name,
unless its section names an equivalent form instead. Each fixture failed
before its change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

## 1. Container `ref` formals in `fork`-`join` branches (`fork_ref_containers`)

A `fork`-`join` branch that named a queue, dynamic or associative `ref`
formal of its task stopped C generation ("container used before its lexical
declaration"). A branch now takes the formal's address like any other `ref`
formal's descriptor and binds the caller's container through it, also in a
nested fork and when it passes the formal on; a wait on the formal in one
branch wakes on another branch's change.

9.3.2 (L11426): "join The parent process blocks until all the processes
spawned by this fork complete."

9.3.2 (L11481-11484): "Within a fork-join_any or fork-join_none block, it
shall be illegal to refer to formal arguments passed by reference other than
in the initialization value expressions of variables declared in a
block_item_declaration of the fork."

13.5.2 (L19138-19141): "When the argument is passed by reference, both the
caller and the subroutine share the same representation of the argument;
therefore, any changes made to the argument, within either the caller or the
subroutine, shall be visible to each other. The semantics of assignments to
variables passed by reference is that changes are seen outside the subroutine
immediately (before the subroutine returns)."

## 2. Nested queues and dynamic arrays as `ref` actuals (`nested_ref_actuals`)

`late(qq[0])`, `add(qq[0])` and `cnt(d["k"])` on `int qq[$][$]` and
`int d[string][]` rejected at the actual ("a queue or dynamic array nested in
a container element as the ref actual of `t` is not supported"). The formal
now binds the element in place, as it already did for a cell of a fixed array
of queues and for a nested associative array: the binding pins the element
for the call, and a task's binding forwards each change to the container's
waiters as it happens. A missing associative entry passed by reference is
created (`aq[5]`), and a 65-bit element type takes the same path.

The cases `A`-`F` hold the element in a task while another branch changes it
through its own name: a whole-element store (`qq[0] = '{7, 8}`) and a method
(`qq[1].push_back(3)`) are seen by the task at once; an insertion before it
(`push_front`) does not move the reference; a popped element (`pop_front`),
an assignment of the containing queue and a deleted associative entry leave
an outdated reference, whose later changes the array does not see. `G` waits
on a `const ref` formal for another process's change.

13.5.2 (L19143-19147): "Only the following shall be legal to pass by
reference: — a variable, — a class property, — a member of an unpacked
structure, or — an element of an unpacked array."

13.5.2 (L19154-19159): "Elements of dynamic arrays, queues, and associative
arrays that are passed by reference may get removed from the array or the
array may get resized before the called subroutine completes. The specific
array element passed by reference shall continue to exist within the scope of
the called subroutines until they complete. Changes made to the values of
array elements by the called subroutine shall not be visible outside the scope
of those subroutines if those array elements were removed from the array
before the changes were made. These references shall be called outdated
references."

13.5.2 (L19165-19167): "— The element of an associative array being
referenced is deleted with the delete() method. — The queue or dynamic array
containing the referenced element is updated by assignment. — The element of
a queue being referenced is deleted by a queue method."

## 3. Record-element members as `ref` actuals (`record_member_refs`)

`add(rq[0].q)` on a queue of records with a queue member rejected ("a queue
or dynamic-array member of a container record element as the ref actual of
`t` is not supported"). The member is bound in place like a nested element,
for queue, associative and fixed arrays of records, `const ref` and a task
that waits. The industry-standard simulator rejects these actuals ("not yet
supported"), so `record_member_refs.out` is its output for the same fixture
with each element replaced by a record variable (`rq[0]` by `r0`, `ra["k"]` by
`r1`, `rf[0]` and `rf[1]` by `r2` and `r3`), which 13.5.2 gives the same
meaning (L19143-19147 above: "a member of an unpacked structure", "an element
of an unpacked array").

## 4. Computed handles in `wait` conditions (`wait_computed_handles`)

`wait (list[0].q.size() > 0)` rejected ("selected through a handle that is
not a variable, formal or property"): the handle was evaluated once into a
local of the statement, which a wait cannot evaluate again. The handle is now
evaluated with the condition, at each check, and the wait also arms on what
selects it: the array and index of `list[i]`, the handle property `sub` of
`list[1].sub.q`, the key of `byname["a"]`. A handle inside an operand the check
skips (the right operand of `&&`) is not evaluated, and the wait does not arm
on it. A call selecting the handle (`get().q`) runs at each check, three times
in the fixture, as in the industry-standard simulator.

9.4.3 (L12032-12034): "The wait statement shall evaluate a condition; and, if
it is false, the procedural statements following the wait statement shall
remain blocked until that condition becomes true before continuing."

11.3.5 (L14430-14431): "Some operators (&&, ||, ->, and ?:) shall use short
circuit evaluation; in other words, some of their operand expressions shall
not be evaluated if their value is not required to determine the final value
of the operation."

The same holds for an event control (`event_computed_handles`): each source
is evaluated with its handle when the control arms and after each wake, and
the control wakes on what selects the handle. A rebinding that leaves the
value unchanged is no event.

9.4.2 (L11807-11809): "An implicit event shall be detected on any change in
the value of the expression. An edge event shall be detected only on the
least significant bit of the expression. A change of value in any operand of
the expression without a change in the result of the expression shall not be
detected as an event."

## 5. Containers a run-time index selects in an element (`runtime_cell_members`, `level_mixes_runtime_cells`, `level_mix_runtime_cell_strings`)

A queue or dynamic array in a fixed array inside a container element,
selected with an index that is not constant (`afq[k][i]` on
`int afq[int][2][$]`, `rq[0].q[i]` of a record member `int q[2][$]`),
rejected ("cannot resolve its array base", "unsupported object method
receiver"); a constant cell of a record's member array rejected too. The cell
is now bound in place through a run-time item locator: reads, element and
whole writes, every method, `foreach` and a task's `ref` formal work on it.
The level-mix fixtures are the six mixes (AFD AFQ DFD DFQ QFD QFQ) of
`ki_simb_defects_7/level_mixes` and `level_mix_strings` that were left. An
index outside the fixed range locates an empty scratch cell, so a read sees
the default and a change is dropped (7.4.6); the industry-standard simulator
instead stops with an error when it takes the reference, so the fixtures do
not use such an index.

7.4.6 (L8236-8237): "The result of reading from an array with an invalid
index shall return the default uninitialized value for the array element
type. Writing to an array with an invalid index shall perform no operation."

## 6. `foreach` below a string key (`foreach_string_levels`)

`foreach (s[k, i, j])` over `int s[string][$][$]` rejected ("selects below a
string key and a queue or dynamic array"). A dynamic level below a string key
that more dynamic levels follow now counts the element the key selects
through an alias of it, bound at each key step, so every level below re-reads
the size of the element its outer loop variables select; an associative level
below walks its keys. The fixtures do not resize an array the loop walks,
which 12.7.3 leaves undefined (L18231-18232).

12.7.3 (L18185-18186): "The foreach-loop is similar to a repeat-loop that uses
the array bounds to specify the repeat count instead of an expression."

## 7. Arrays selected through calls (`foreach_call_steps`)

`foreach` over a keyed or nested array whose handle comes from a call
(`foreach (get().aq[k, i])`) rejected, and a selection that calls a function
(`foreach (aq[f()][i])`) rejected or (`foreach (aa[f()][k])`) was evaluated
once. The text does not say how often the array expression is evaluated;
decision S12-D1 evaluates it at each bound test of an indexed level and now
also at each key step of a keyed level, at every level: the handle locals
are declared before the loop and assigned before each test and step, and
each level below a called selection binds it again in each of its tests and
steps (`ki_simb_defects_8/foreach_called_levels`). The call
counts are those the industry-standard simulator prints (`calls 8` for
`get().aq[k, i]` with two keys and three elements).

## 8. Fixed levels inside a selected element (`foreach_fixed_cells`)

`foreach (af[3][j, i])` on `int af[int][2][$]` rejected ("is not supported
for this element"). The fixed levels of the element now count between their
bounds and select the cell of its fixed array, which the next level binds
and sizes at every test; the element may be selected by a run-time index, a
string key or several fixed levels (`qf2[0][a, b, i]`).

## 9. Reports formatted after their statement (`deferred_nested_reports`)

`%p` of a queue nested in a container element or of a record element's queue
member in `$strobe` and `$monitor`, and a class property through a computed
handle (`list[i].q.size()`), rejected. The statement no longer binds these
before the call: the report binds them, and evaluates the handle, each time
it evaluates its arguments, at the end of the time slot, and a monitor whose
argument goes through a computed handle compares its values at the end of
every slot. The industry-standard simulator rejects a queue argument of
these tasks and prints a property through a handle as it stood at the call
(S25-D9), so `deferred_nested_reports.out` is its output of
`$display` calls placed after the last change of each slot, in the order of
S25-D6 (monitor before strobe).

21.2.2 (L36480-36481): "That time is the end of the current simulation time,
when all the simulation events have occurred for that simulation time, just
before simulation time is advanced."

21.2.3 (L36516-36518): "each time a variable or an expression in the argument
list changes value [...] the entire argument list is displayed at the end of
the time step"
