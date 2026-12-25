# simb-defects-13: record and container forms left open by simb-defects-12

Reduced cases run by `tests/sim_feature_completion/ki_simb_defects_13.rs`.
Every `.out` is the output of an industry-standard simulator for the fixture
of the same name, unless its section says the expected output follows the
clause instead. Each fixture failed before its change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

## Whole member arrays held in one item, and their cells (`slot_member_array*`)

A subroutine record or a class record property holds a member array of at
least 16 cells (`e_t big[20]` of `m_t`) in one item of its value. That array
could not be assigned as a whole (`r.big = s.big`: "hierarchical assignment
target ... is not supported"), nor read whole into a module record member, a
fixed, dynamic or queue array; and when its cells hold queue, dynamic or
associative members, no cell could be copied whole (`r.big[15] = s.big[15]`,
`v = r.big[15]`, `r.big[15] = v`). A whole-record assignment between such a
record and a package or module record failed with "incompatible leaf
layouts", and a nonblocking write of a whole cell selected at run time
(`r.big[j] <= s.big[i]`) was rejected as a write to an automatic record. The
member array now moves as one container of its cells, and a cell moves leaf
by leaf with each array nested in it copied by its item path.

- `slot_member_arrays`: static and automatic subroutine records, a nested
  record, class properties, package and module records, fixed, dynamic and
  queue arrays on the other side, constant and run-time cell indices, a row
  of a two-dimensional member array, and cells without dynamic members,
  also assigned nonblocking.
- `slot_member_array_nbas`: the nonblocking forms with queue, associative
  and string members in the cells, with and without intra-assignment
  delays, and package and module records on the other side. The expected
  output follows the clauses, checked by hand line by line: the
  industry-standard simulator rejects nonblocking assignments to records
  with dynamic members ("Dynamic type in non-blocking assignment"), although
  the clause below bars only writes to members or elements of dynamic
  variables.

7.2.2 (L7765): "A structure can be assigned as a whole and passed to or from
a subroutine as a whole."

7.6 (L8436-8441): "Assignment shall be done by assigning each element of the
source array to the corresponding element of the target array. Correspondence
between elements is determined by the left-to-right order of elements in each
array. [...] If the target of the assignment is a queue or dynamic array, it
shall be resized to have the same number of elements as the source expression
and assignment shall then follow the same left-to-right element
correspondence as described above."

6.21 (L7007-7008): "Automatic variables and members or elements of dynamic
variables—class properties and dynamically sized variables—shall not be
written with nonblocking, continuous, or procedural continuous assignments."

10.4.2 (L13079): "The nonblocking procedural assignments shall be evaluated
in two steps as discussed in Clause 4."

4.9.4 (L3535-3538): "A nonblocking assignment statement (see 10.4.2) always
computes the updated value and schedules the update as an NBA update event,
either in the current time step if the delay is zero or as a future event if
the delay is nonzero. The values in effect when the update is placed in the
event region are used to compute both the right-hand value and the left-hand
target."

9.4.5 (L12123-12124): "An intra-assignment delay or event control shall
delay the assignment of the new value to the left-hand side, but the
right-hand expression shall be evaluated before the delay, instead of after
the delay."
