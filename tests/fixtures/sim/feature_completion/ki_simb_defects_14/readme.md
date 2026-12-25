# simb-defects-14: record forms left open by simb-defects-13

Reduced cases run by `tests/sim_feature_completion/ki_simb_defects_14.rs`.
Every `.out` is the output of an industry-standard simulator for the fixture
of the same name, unless its section says the expected output follows the
clause instead. Each fixture failed before its change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

## Nonblocking writes below a member-array cell of a record element (`member_cell_nbas`)

A record element of a module array whose type has queue members
(`m_t arr[2]`, `e_t sm[2]` with `int q[$]`) could not be written nonblocking
below a cell of one of its member arrays: a whole queue member
(`arr[1].sm[1].q <= '{1, x}`) was rejected with the misleading "is only
supported in assignment, call and system-task statements", and an integral
member (`arr[1].sm[1].v <= 5`, `arr[1].big[4].v <= 6`) stopped with an
invalid-IR error ("nonblocking assignment requires persistent target
storage"). A member path that starts at such a cell now names a member of
the element, so the write is queued like one of a direct member: the value
is taken at issue and the item is found again when the NBA region commits
it, also after a blocking assignment replaced the element.

The fixture writes a whole queue, an integral, string and real member of a
cell of a 2-cell member array, an integral member of a cell of a 20-cell and
of a two-dimensional member array, twice to one member, once with an
intra-assignment delay, and into an element replaced before the NBA region;
a waiter on a written member wakes in the NBA region. The expected output
follows the clauses, checked by hand line by line: the industry-standard
simulator rejects nonblocking assignments to members of records with
dynamic members ("Dynamic type in non-blocking assignment"), which the
clause below does not bar for a static record. A whole queue member below a
cell of a member array of 16 or more cells, and a timed write of a queue
member below any cell, keep their located "not supported" errors.

6.21 (L7007-7008): "Automatic variables and members or elements of dynamic
variables—class properties and dynamically sized variables—shall not be
written with nonblocking, continuous, or procedural continuous assignments."

4.9.4 (L3535-3538): "A nonblocking assignment statement (see 10.4.2) always
computes the updated value and schedules the update as an NBA update event,
either in the current time step if the delay is zero or as a future event if
the delay is nonzero. The values in effect when the update is placed in the
event region are used to compute both the right-hand value and the left-hand
target."

4.6 (L3443-3444): "Nonblocking assignment updates shall be performed in the
order the statements were executed (see 10.4.2)."

9.4.5 (L12123-12124): "An intra-assignment delay or event control shall
delay the assignment of the new value to the left-hand side, but the
right-hand expression shall be evaluated before the delay, instead of after
the delay."
