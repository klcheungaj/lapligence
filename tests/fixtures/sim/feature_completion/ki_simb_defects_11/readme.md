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

## `%p` of a conditional container value (`pattern_conditional_*`)

`$display("%p", c ? qq[5] : t)` rejected ("only a whole queue, dynamic or
associative array, a queue slice or a call result can be printed"), also
with plain variables. The value is now built in a temporary of the
conditional's type as a conditional assignment builds it: the selected arm,
or both arms merged element by element for an ambiguous condition
(R05-D2), and printed from it.

- `pattern_conditional_containers`: plain queues, dynamic and associative
  arrays, a queue nested in an associative array (also at a run-time key),
  string, record and handle elements, a nested conditional, class
  properties through `this` and a handle, a call result, a row of a fixed
  array of queues, `$sformatf` and ambiguous conditions. The arms of the
  ambiguous lines differ in every bit where they differ: the
  industry-standard simulator combines differing integral elements bit by
  bit, while llg returns the default as the clause says (R05-D2). Left out:
  a one-element queue slice as an arm, which that simulator prints as a
  singular value although the conditional is a queue, and `%0p`, llg's
  shorter form (S24-D2).
- `pattern_conditional_deferred`: `$strobe` and `$monitor` evaluate the
  argument when they print. The expected output follows the clauses: the
  industry-standard simulator rejects such an argument of `$strobe`
  ("Illegal argument ... is passed to system task $strobe").

11.4.11 (L15213-15215): "Otherwise, both first expression and second
expression shall be evaluated, and their results shall be combined element
by element. If the elements match, the element is returned. If they do not
match, then the default-uninitialized value for that element’s type shall be
returned."

21.2.2 (L36481-36483): "The system task $strobe provides the ability to
display simulation data at a selected time. That time is the end of the
current simulation time, when all the simulation events have occurred for
that simulation time, just before simulation time is advanced."

21.2.3 (L36516-36518): "When a $monitor task is invoked with one or more
arguments, the simulator sets up a mechanism whereby each time a variable or
an expression in the argument list changes value—with the exception of the
$time, $stime, or $realtime system functions—the entire argument list is
displayed at the end of the time step ..."

## Spaces after fixed arrays of integral records (`pattern_record_arrays`)

A fixed array of records whose members are all integral, real, enum or
chandle values (`ii_t e[2]`, `ii_t = {int k; int v;}`) printed one space
after its closing brace wherever it was printed (decision S24-D2). The
industry-standard simulator decides it by the printed value, as the case
shows:

- In a value made only of such values that is not read as an element of a
  queue, dynamic or associative array (a module or automatic record, a
  formal, a class property selected through a handle, a function result, an
  element of a fixed array, a member below a queue element), each innermost
  row of such an array ends with a space at every place: the array itself
  when it has one dimension, the rows of the last dimension otherwise
  (`'{'{'{k:0, v:0}, '{k:0, v:0}} , '{'{k:0, v:0}, '{k:0, v:0}} }`).
- In any other value (one holding a string, a queue or a handle, an object,
  a queue, dynamic or associative array, or an element of one printed alone:
  `qr[0]`, `ar["b"]`, `qa[0]`) only an array that is itself an element of a
  queue, dynamic or associative array has the space, after its outermost
  brace.

The pattern walker now knows the printed value's kind (`LLG_PATTERN_BITS`)
and the elements of queues, dynamic and associative arrays
(`LLG_PATTERN_AT_CONTAINED`); the module-record template applies the same
rule. Left out: four selections llg does not print (a member array of a
queue or associative element, `qr[0].e`), a static class property, a
conditional of records (which the simulator prints as `x`), a null chandle
member (printed as `0`, where the clause prints `null`, L36414) and
multidimensional arrays of records in values of the second kind, which the
simulator prints as one flat list (`'{e:'{'{k:0, v:0}, '{k:0, v:0},
'{k:0, v:0}, '{k:0, v:0}}, s:""}` for `ii_t e[2][2]`); llg keeps their rows
and gives them no space.

21.2.1.7 (L36402-36404): "The use of white space is implementation
dependent; however the output shall be a legal interpretation of the
assignment pattern syntax (see 10.8)."

## Rows of fixed arrays of containers (`pattern_container_rows`)

The known issue "Fixed arrays of containers: row spacing" said that a
two-dimensional fixed array of queues prints no space after its inner
closing braces. That was stale: since the change that spaces nested fixed
arrays of containers (decision S24-D2), every non-empty inner row ends with
a space, the printed array's outermost brace has none, and the array as a
record member or queue element has one, as the industry-standard simulator
prints them, for queues, dynamic and associative arrays, two and three
dimensions, record members and queue elements. The case passes before this
change too; it keeps the issue's reproduction covered.

21.2.1.7 (L36402-36404): "The use of white space is implementation
dependent; however the output shall be a legal interpretation of the
assignment pattern syntax (see 10.8)."
