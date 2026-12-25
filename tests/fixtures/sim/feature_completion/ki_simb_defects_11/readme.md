# simb-defects-11: members below record columns and the last `%p` forms

Reduced cases run by `tests/sim_feature_completion/ki_simb_defects_11.rs`.
Every `.out` is the output of an industry-standard simulator for the fixture
of the same name, unless its section says the expected output follows the
clause instead. Each fixture failed before its change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

## Queue members below cells of member arrays of 16 or more cells

A class record property or a subroutine record (an automatic or static
local, a formal, a function result) holds a member array of at least 16
cells (`e_t big[20]` of `m_t`) in one item of its value, and a queue,
dynamic or associative member of a cell (`h.m.big[19].q`, `t.big[k].q`) is a
slot nested in that item, which no companion container holds. Every use of
it rejected with CODEGEN-009 ("... is supported only through a `ref` formal
bound to the element"), a run-time cell index with "unsupported object method
receiver". A statement, condition, loop header, wait or report now binds an
alias of the nested slot in place, locating the cell once (a run-time index
too), and a change through the alias is a store into the record: it wakes the
record's waiters, record watches and `ref` formals, and reloads the mirrors
of `ref` formals bound to the cell.

- `slot_member_uses` (class record property): (a) the twelve forms of the
  report (push, read, run-time index, element write, whole assignment, pop,
  delete, sum, `foreach`, `if`, a module record, insert); (b) loop headers,
  `case`, calls (function result, output, inout and input formals),
  conditional operators, two members in one statement, a method through
  `this`, set membership, reductions, ordering and locator methods,
  equality, pops in one expression, `$` selects, slices, streaming,
  increments and `$sformatf`; (c) delay controls, a timed assignment value,
  mutating loop headers, `$strobe`, an immediate assertion, automatic block
  initializers, `$size`, `foreach` writes, a task output, concatenation, a
  fork in a task and `do`-`while`.
- `slot_member_records`: (a) subroutine records and record formals bound to
  a class property and a module record; (b) dynamic, associative (with
  `exists`, `delete`, `foreach`), string, record and byte queue members and a
  queue in a nested record; (c) 100,000-cell member arrays, every cell
  written and read at run-time indices.

7.10 (L8975-8980): "A queue is a variable-size, ordered collection of
homogeneous elements. ... Thus, like arrays, queues can be manipulated using
the indexing, concatenation, slicing operator syntax, and equality
operators."

The `ref` actual forms (`fref(h.m.big[19].q)` with `ref int r[$]`) and a cell
index out of range are left out of `slot_member_uses`: the
industry-standard simulator rejects the first ("Hierarchical reference to a
structure array member connected to function ref-port is not supported") and
stops the run at the second ("Reference To Out Of Bound Array Word"), where
7.4.6 drops the write. `$strobe` prints sizes and elements: the simulator
rejects a queue member as its argument.

## Observers of writes through the alias (`slot_member_observers`)

Waits on the class property (also in a method and at a run-time cell index),
a task `ref` formal bound to the cell (`watch_cell(h.m.big[19])`), a push
through a whole-record `ref` formal (`push_ref(h.m)`), an event control on an
element, waits on a static subroutine record and a cell index out of range.
The expected output follows the clauses, checked by hand line by line: the
industry-standard simulator rejects a cell bound to a task `ref` formal
("Select of an array connected to task ref-port is not supported in this
context"), and in reduced runs of the other forms its waits on the static
record and on the property after the push through the record formal never
resume, although the size printed later shows the push.

9.4.3 (L12032-12033): "The wait statement shall evaluate a condition; and, if
it is false, the procedural statements following the wait statement shall
remain blocked until that condition becomes true before continuing."

13.5.2 (L19138-19141): "When the argument is passed by reference, both the
caller and the subroutine share the same representation of the argument;
therefore, any changes made to the argument, within either the caller or the
subroutine, shall be visible to each other. The semantics of assignments to
variables passed by reference is that changes are seen outside the
subroutine immediately (before the subroutine returns)."

7.4.6 (L8235-8237): "If an index expression is out of the address bounds or
if any bit in the address is X or Z, then the index shall be invalid. The
result of reading from an array with an invalid index shall return the
default uninitialized value for the array element type. Writing to an array
with an invalid index shall perform no operation."

## Forms no alias serves (`neg_slot_member_*`)

A statement's alias lives for that statement only, so the member rejects at
its location as the target of a timing-controlled assignment
(`neg_slot_member_timed_target`, stored when the delay ends), as a returned
value (`neg_slot_member_returned`) and as the `ref` actual of a task
(`neg_slot_member_task_ref`), which may wait while it changes the array and
whose changes the alias would publish only when it returns. The
industry-standard simulator rejects the last form too.
