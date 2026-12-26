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

## Fixed arrays of records from dynamic arrays and queues (`record_array_from_container`, `fixed_record_size_mismatch`)

`arr = d` with `p_t arr[3]` and `p_t d[]` of records of integral members was
rejected as "real dynamic or queue array to fixed unpacked-array
assignment ... is not supported": such an array holds each cell as one
packed image, while the container holds each element as a record value. An
element now reads as the packed image of its integral members, so the
assignment copies element for element after the run-time size check, and an
element reads whole into a fixed-array cell or a class property
(`arr[0] = d[k]`, `two[1] = q[0]`, `h.p = q[1]`; formerly the located limit
`neg_record_container_element_to_fixed` of `ki_audit`). A record element also compares with
such a cell (`arr[1] == d[1]`, `===`): the equality of integral members is the
equality of their concatenation, unknown bits included. A fixed array of
records with a queue member (`e_t earr[2]`, held as a fixed view) was
rejected from a dynamic array ("resizable container assignment ... is not
supported") and, from a queue of another size, was silently resized; it now
copies only a source of its own size and stops the run otherwise, as the
packed path does. The fixture covers module variables, class properties and
automatic variables, X and Z bits, a nested record member and a run-time
index.

The reverse direction is rejected as an element copy instead of as a
bit-stream cast ("bit-stream cast destination requires a packed container
element"); since simb-defects-15 a whole module array copies (`d = arr`,
`ki_simb_defects_15`), since simb-defects-16 so do a subroutine's array, a
constant slice and a row (`d = la`, `ki_simb_defects_16`), and
`neg_dynamic_from_record_array` keeps the rejection of the form still not
supported, a slice at a run-time position of an array wider than the
runtime's largest bit-stream (`d = big[k+:2]`).

7.6 (L8421-8425): "A fixed-size unpacked array, dynamic array or queue, or a
slice of such an array, shall be assignment compatible with any other such
array or slice if all the following conditions are satisfied: — The element
types of source and target shall be equivalent. — If the target is a
fixed-size array or a slice, the source array shall have the same number of
elements as the target."

7.6 (L8436-8437): "Assignment shall be done by assigning each element of the
source array to the corresponding element of the target array."

7.6 (L8458-8461): "When a dynamic array or queue is assigned to a fixed-size
array, the size of the source array cannot be determined until run time. An
attempt to copy a dynamic array or queue into a fixed-size array target
having a different number of elements shall result in a run time error and no
operation shall be performed."

11.2.2 (L14175): "Aggregate expressions can also be compared with equality or
inequality operators."

11.4.5 (L14775-14776): "These four operators compare operands bit for bit."

11.4.5 (L14794-14795): "For the logical equality and logical inequality
operators (== and !=), if, due to unknown or high-impedance bits in the
operands, the relation is ambiguous, then the result shall be a 1-bit
unknown value (x)."
