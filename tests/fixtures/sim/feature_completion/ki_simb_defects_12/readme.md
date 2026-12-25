# simb-defects-12: defects noticed by simb-defects-11

Reduced cases run by `tests/sim_feature_completion/ki_simb_defects_12.rs`.
Every `.out` is the output of an industry-standard simulator for the fixture
of the same name, unless its section says the expected output follows the
clause instead. Each fixture failed before its change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

## Whole-record NBAs of static subroutine records (`static_record_nba_*`)

A static task or function record holds a member array of at least 16 cells
(`e_t big[20]` of `m_t`) in one item of its value when the cells hold a
string, chandle, real or container member. A whole-record nonblocking
assignment (`r <= s`) queued every other member, but copied that item at
once, so a blocking write to a cell later in the same time step survived the
commit, a later NBA of the same record lost to it, an intra-assignment delay
had no effect on it and a wait on a cell never woke. The item is now copied
when the assignment is executed and written when the update commits, found
again in the record then, like the record's other members.

- `static_record_nba_slots`: real, integral and chandle cells; a record
  nested in a record; two NBAs in one time step; a run-time cell index; an
  NBA in a static function; waits on a cell; a module record as a control.
- `static_record_nba_slot_containers`: queue and string members in the
  cells, a source changed after the assignment, intra-assignment delays,
  two NBAs in one time step, a static function and a wait on a cell. The
  expected output follows the clauses, checked by hand line by line: the
  industry-standard simulator rejects nonblocking assignments to records
  with dynamic members ("Dynamic type in non-blocking assignment"), strings
  included, and intra-assignment delays of unpacked structures ("not
  supported").

10.4.2 (L13079-13080): "The nonblocking procedural assignments shall be
evaluated in two steps as discussed in Clause 4."

4.9.4 (L3536-3539): "A nonblocking assignment statement (see 10.4.2) always
computes the updated value and schedules the update as an NBA update event,
either in the current time step if the delay is zero or as a future event if
the delay is nonzero. The values in effect when the update is placed in the
event region are used to compute both the right-hand value and the left-hand
target."

10.4.2 (L13170-13173): "The order of the execution of distinct nonblocking
assignments to a given variable shall be preserved. In other words, if there
is clear ordering of the execution of a set of nonblocking assignments, then
the order of the resulting updates of the destination of the nonblocking
assignments shall be the same as the ordering of the execution (see 4.6)."

9.4.5 (L12123-12124): "An intra-assignment delay or event control shall
delay the assignment of the new value to the left-hand side, but the
right-hand expression shall be evaluated before the delay, instead of after
the delay."

9.4.2 (L11767-11768): "The execution of a procedural statement can be
synchronized with a value change on a net or variable or the occurrence of a
declared event."

## Module fixed arrays of integral records as container elements (`record_array_rows*`)

A module fixed array of records whose members are all integral
(`ii_t fa[2]`, `ii_t = {int k; int v;}`) stores each record as one packed
image, first member in the leading bits. Pushing it into a queue of such
arrays (`qa.push_back(fa)`) failed with the internal error CODEGEN-006
("native record assignment ... has no record source"); copying an element
back (`fb = qa[0]`) failed with "container element access ... requires a
scalar value". Each cell now moves between the array and the element's
items in one runtime loop over the cells, splitting or joining the image
by the same rule as descriptor arrays already did.

- `record_array_rows`: `push_back`, `push_front`, `insert`, element
  assignment of queues, dynamic and associative arrays; copies back from
  each, blocking and nonblocking (a wait on a cell wakes at the commit);
  records with four-state, signed and array members; 20 and 5,000 cells.
  The industry-standard simulator stops with an internal assertion at an
  unpacked array concatenation of such arrays, so the concatenations are in
  the next case.
- `record_array_rows_concat`: the array as an item of unpacked array
  concatenations, and a two-dimensional array pushed and copied back. The
  expected output follows the clauses, checked by hand line by line: the
  industry-standard simulator stops at the concatenation and, in
  simb-defects-11, at pushing two-dimensional record arrays.
- `neg_record_array_row_conditional`: such an array from a conditional
  operator (also a function result) as a whole value rejects at the source
  ("... is not supported; assign it to an array variable first"), as only
  an array variable holds the images.

7.10.2.7 (L9145): "The push_back() method inserts the given element at the
end of the queue."

7.6 (L8421-8425): "A fixed-size unpacked array, dynamic array or queue, or a
slice of such an array, shall be assignment compatible with any other such
array or slice if all the following conditions are satisfied: — The element
types of source and target shall be equivalent. — If the target is a
fixed-size array or a slice, the source array shall have the same number of
elements as the target."

10.10 (L13824-13826): "An item whose self-determined type is
assignment-compatible with the element type of the target array shall
represent a single element"

## `%p` of selections below container elements (`pattern_element_members*`)

`%p` of a sub-record, a member array or a cell of one selected below an
element of a queue, dynamic or associative array (`qr[0].e`, `ar["b"].e`,
`qr[0].e[1]`, `qrr[0].r`) rejected ("its storage cannot be read as one value
here"): only a whole element was read leaf by leaf. A selection with
constant indices below the element now reads the leaves under it in place,
and one with a run-time index below the element reads each leaf through the
selection's locator, which finds the selected cell (or the default for an
invalid index) at each read. Following decision S24-D2 such a selection is
again a bit-like value, so its fixed arrays of records are spaced.

- `pattern_element_members`: member arrays, cells and sub-records of queue,
  associative and dynamic array elements, at constant and run-time element
  and cell indices, below a queue of queues and a class property, a record
  with a string member, `$sformatf` and two arguments in one call.
- `pattern_element_members_deferred`: `$strobe` and `$monitor` read the
  selection when they print, and a cell index out of range reads the
  default. The expected output follows the clauses, checked by hand line by
  line: the industry-standard simulator rejects such arguments of `$strobe`
  ("Illegal argument ... is passed to system task $strobe") and `$monitor`
  ("Unsupported SystemVerilog feature").

21.2.1.7 (L36387-36389): "The %p format specifier may be used to print
aggregate expressions such as unpacked structures, arrays, and unions. For
unpacked structure data types, it shall print the value as an assignment
pattern with named elements."

21.2.2 (L36481-36483): "The system task $strobe provides the ability to
display simulation data at a selected time. That time is the end of the
current simulation time, when all the simulation events have occurred for
that simulation time, just before simulation time is advanced."

21.2.3 (L36516-36518): "When a $monitor task is invoked with one or more
arguments, the simulator sets up a mechanism whereby each time a variable or
an expression in the argument list changes value—with the exception of the
$time, $stime, or $realtime system functions—the entire argument list is
displayed at the end of the time step ..."

7.4.6 (L8235-8237): "If an index expression is out of the address bounds or
if any bit in the address is X or Z, then the index shall be invalid. The
result of reading from an array with an invalid index shall return the
default uninitialized value for the array element type."

## Multi-dimensional member arrays through a class handle (`class_member_arrays_2d*`)

A cell of a two- or three-dimensional record member array of a class
property reached through a handle (`h.m.big[2][2].v`, `h.nxt.m.big[3][4]`)
rejected ("hierarchical assignment target ... only plain per-instance
signals are", "hierarchical reference ... is not supported", "unsupported
object method receiver"), while a one-dimensional one worked. The frontend
keeps the select of the leading indices as a child of a select of several
unpacked dimensions, so the path naming the handle and the property sits
below that child; the finders of that path looked at the direct children
only. They now share `select_path_child`, which also searches the nested
select: the packed-property projection, the native value path and its
located selects, and the dependencies a task waiting on a `ref` formal bound
to such a cell takes (which found nothing, so the wait slept).

- `class_member_arrays_2d`: packed properties with 2x2, 4x5 and 2x3x4 member
  arrays, native properties with a string member and with queue members
  below 2x2 and 4x5 cells (fewer and 16 or more cells), constant and run-time
  indices, whole cells and rows, a handle chain and a method's `this`.
- `class_member_arrays_2d_waits`: an invalid run-time index reads the default
  and drops writes, and tasks waiting on `ref` formals bound to such cells
  wake. The expected output follows the clauses, checked by hand line by
  line: the industry-standard simulator rejects such `ref` actuals ("not yet
  supported") and stops the run at the invalid index ("Reference To Out Of
  Bound Array Word").

7.4.5 (L8122-8123): "A multidimensional array is an array of arrays.
Multidimensional arrays can be declared by including multiple dimensions in
a single declaration."

8.5 (L9716): "The data fields of an object can be used by qualifying class
property names with an instance name."

7.4.6 (L8235-8237): "If an index expression is out of the address bounds or
if any bit in the address is X or Z, then the index shall be invalid. The
result of reading from an array with an invalid index shall return the
default uninitialized value for the array element type. Writing to an array
with an invalid index shall perform no operation."

13.5.2 (L19103-19104): "Arguments passed by reference are not copied into the
subroutine area, rather, a reference to the original argument is passed to
the subroutine. The subroutine can then access the argument data via the
reference."

9.4.2 (L11807): "An implicit event shall be detected on any change in the
value of the expression."

## Queues in member-array cells of container elements (`record_array_slot_member*`)

A queue in a cell of a record member array of 16 or more cells, below an
element of an array of such records (`arr[1].big[4].q` of `m_t arr[2]`),
rejected: a method call with "unsupported object method receiver", a
run-time cell index with "staged element member has no container". The
element holds that member array in one item, so the queue has no container
leaf of its own; a statement stages it only when a run-time index selects
it, and then looked for such a leaf. Such a queue is now always staged
through its selection's locator, with its type taken from the element type,
and a select of an element of it (`arr[1].big[4].q[0]`, also
`qs[0].sm[1].q[0]` below a smaller member array, which rejected too) finds
the staged queue through the select's path child.

- `record_array_slot_members`: module fixed, queue, associative and dynamic
  arrays of records and a class property array, constant and run-time
  element and cell indices, a 4x5 member array, methods, element selects,
  whole-queue copies in and out, `foreach`, a `wait` on the size, and whole
  element copies after changes through the alias.
- `record_array_slot_member_refs`: such queues as the `ref` actuals of a
  function and of a task that waits, and at invalid cell and element indices.
  The expected output follows the clauses, checked by hand line by line:
  the industry-standard simulator rejects such `ref` actuals ("not yet
  supported").

7.4 (L8053-8054): "Unpacked arrays can be made of any data type. Arrays
whose elements are themselves arrays are declared as multidimensional arrays
(see 7.4.5)."

7.10.2.7 (L9145): "The push_back() method inserts the given element at the
end of the queue."

13.5.2 (L19103-19104): "Arguments passed by reference are not copied into the
subroutine area, rather, a reference to the original argument is passed to
the subroutine. The subroutine can then access the argument data via the
reference."

7.4.6 (L8235-8237): "If an index expression is out of the address bounds or
if any bit in the address is X or Z, then the index shall be invalid. The
result of reading from an array with an invalid index shall return the
default uninitialized value for the array element type. Writing to an array
with an invalid index shall perform no operation."
