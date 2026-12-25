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
