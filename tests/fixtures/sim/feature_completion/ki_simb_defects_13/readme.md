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

## Containers of fixed arrays of integral records (`record_array_elements`)

A queue, dynamic or associative array whose elements are fixed arrays of
records with integral members (`ii_t qa[$][2]` written `ii2_t qa[$]`) keeps
each element as items. Comparing an element with an array variable
(`qa[0] == fa`) failed with "native record comparison ... needs record
variables on both sides", a pop into an array variable (`fb = qa.pop_back()`)
with "unsupported expression", and a cell of an element read whole into an
array cell, compared, or read at a run-time index (`fb[0] = qa[0][1]`,
`qa[0][1] == fa[1]`, `e = qa[0][i]`) with "cannot resolve its array base".
The array variable now becomes an element-typed value for the comparison, a
pop moves the element into a lexical value whose items fill the array, and a
cell reads as the packed image of its members' leaves. Four-state members,
a real-cell array, nonblocking pops and dynamic and associative arrays are
covered.

The expected output agrees with the industry-standard simulator except for
three lines, which follow the clauses: `ne 0 1 1`, `dyn 1 0 assoc 1 0` and
`lx2 0 1`. That simulator compares an element of such a queue or associative
array with an array variable as equal when they differ only in a cell after
the first (it prints `ne 1 0 0`, `assoc 1 1` and `lx2 1 0`; a probe shows the
same for `[1].k` and `[1].v` of a two-cell array, while a difference in `[0]`
compares unequal and two array variables compare correctly), which 7.4.3
does not allow.

7.4.3 (L8089-8095): "The following operations can be performed on all
arrays, packed or unpacked. [...] — Equality operations on the array or
slice of the array, e.g., A==B, A[i:j] != B[i:j]"

11.2.2 (L14174-14175): "Aggregate expressions can be copied in an
assignment, through a port, or as an argument to a subroutine. Aggregate
expressions can also be compared with equality or inequality operators."

7.10.2.5 (L9129): "The pop_back() method removes and returns the last
element of the queue."

## Constant indices outside member arrays of native values (`constant_index_oob`)

A constant index outside a member array of a class property record selected
through a handle (`h.k.big[25].v`, `h.k.sm[4].v`, `h.d.big[1][9].v` of
`f_t big[4][5]`) or of a static or automatic subroutine record
(`u.big[22].v`, `u.sm[-1].r`) rejected: a read with "hierarchical reference
... is not supported" or "native record selection ... does not name a
member", a write with "hierarchical assignment target". A module record
already read the default. Such a select now takes the located form a
run-time index takes, which reads the default of the element type and drops
a write; an in-range constant still names its item directly. The frontend's
`IndexOOB` warning stays at each select (the test checks two of them),
along with the lint's `out-of-range-select`.

The output without `-D DYN` agrees with the industry-standard simulator.
`-D DYN` adds records with queue and string members (`dyn` and `dyn sub`):
that simulator stops at the first such read ("Reference To Out Of Bound
Array Word"), so those two lines follow the clauses.

7.4.6 (L8235-8238): "If an index expression is out of the address bounds or
if any bit in the address is X or Z, then the index shall be invalid. The
result of reading from an array with an invalid index shall return the
default uninitialized value for the array element type. Writing to an array
with an invalid index shall perform no operation. Implementations may issue
a warning if an invalid index occurs for a read or write operation of an
array."

## Timing-controlled whole-array targets (`timed_container_targets`, `neg_timed_element_member`)

A whole queue, dynamic or associative array as the target of a blocking
assignment with an intra-assignment delay or event control rejected: a
module array with "cannot resolve assignment target", a module record member
with "unpacked member ... has unresolved width", a subroutine record member
with "blocking delayed assignment of this native record shape", a member
below a member-array cell of a record element of an array with the
misleading "hierarchical assignment target". An event-controlled
nonblocking write of a whole module array rejected the same way. The value
is now evaluated into a lexical copy when the statement runs and replaces
the array when the control has passed, wherever the array is resolved then:
module, automatic and static subroutine arrays and record members, class
properties through a handle (`h.cq = #2 '{9}` writes the object `h` names
after the delay, not `h2`, which `h` named at issue), interface arrays
directly and through a virtual interface. An event-controlled nonblocking
write of a module array or a module record member queues the value taken at
issue (`-D NBA`, in a process of its own). A timed nonblocking write of an
automatic or class-property array is illegal, as untimed (6.21); one through
a virtual interface, which has no queued form, now says so.

A queue member of a record element of an array (`arr[1].q2`, `arr[1].big[4].q`
of a member array of 20 cells, and elements of them) is bound only around
statements without timing control, so as such a target it still rejects,
now at its location with a message naming the form; so does a nonblocking
write with a delay of a queue below a member-array cell of such an element
(`-D NBA`).

The industry-standard simulator rejects every timing-controlled assignment
of these arrays ("Variable sized array not supported on the right-hand side
of this statement", and "Dynamic type in non-blocking assignment"), so the
expected output follows the clauses; each line was checked by hand against
the timeline in the fixture.

9.4.5 (L12123-12124): "An intra-assignment delay or event control shall
delay the assignment of the new value to the left-hand side, but the
right-hand expression shall be evaluated before the delay, instead of after
the delay."

9.4.5 Table 9-3 (L12175-12177): "a = #5 b; [...] begin temp = b; #5 a =
temp; end"

6.21 (L7006-7007): "Automatic variables and members or elements of dynamic
variables—class properties and dynamically sized variables—shall not be
written with nonblocking, continuous, or procedural continuous
assignments."

## Container members of member-array cells selected at run time (`member_cell_containers`, `neg_member_cell_condition`)

Below 16 cells each cell of a record member array keeps its queue, dynamic
and associative members as arrays of their own, so a run-time cell select
(`s.e[i].q`, `mr.e[i].q`, `h.m.e[i].q`) named no array: "unsupported object
method receiver", "cannot resolve its array base" or "hierarchical
assignment target". An assignment without timing control, a call, a system
task or a `return` statement naming such a member now lowers once per cell
under a decision tree over the index, taken when the statement starts
(S07-D16), and once more for an index selecting no cell, where the member is
an empty array of its type that the statement may change without effect.
A constant index outside such an array (`s.e[6].q`, `mr.e[7].q`,
`h.m.e[-1].q`), which rejected too ("does not name a member", "unsupported
object method receiver"), lowers that branch alone, completing
`constant_index_oob` for container members below 16 cells. Statements whose
selections multiply past 256 branches reject. A condition,
loop header, wait or timed assignment evaluates the member again or after
the statement starts, so there it rejects at the member, with a message
naming the forms that work (`neg_member_cell_condition`, `-D WAIT`).

The output without `-D CLAUSES` agrees with the industry-standard simulator.
`-D CLAUSES` adds indices selecting no cell (`none`, `constant`, `constant
module`) and nonblocking writes of a module record's member (`before`,
`nba`, `nba none`): that simulator stops at the first ("Reference To Out Of
Bound Array Word") and rejects the others ("Dynamic type in non-blocking
assignment"), so those lines follow the clauses.

7.4.6 (L8235-8238), quoted above for `constant_index_oob`.

10.4.2 (L13044-13046): "The nonblocking procedural assignment allows
assignment scheduling without blocking the procedural flow. The nonblocking
procedural assignment statement can be used whenever several variable
assignments within the same time step can be made without regard to order
or dependence upon each other."

## Arrays of 2049 to 4096 records as container elements (`record_array_leaf_limit`)

A native value keeps the cells of a fixed array up to 4096 cells one leaf
per scalar member, and at most 4096 leaves in all, so a queue, dynamic or
associative array whose elements are fixed arrays of 2049 to 4096
two-member records rejected ("native record has more than 4096 leaves");
above 4096 cells the array was already one item. An element whose cells
would pass the limit is now held as one item at any size. The test runs
`-D N=2049` and `-D N=4096` and prints the same.

The expected output agrees with the industry-standard simulator except for
the last value of `cell`: after `qa[0][7].k = 9` the element differs from
`fa` in cell 7, so `qa[0] == fa` is 0; that simulator prints 1, the
first-cell comparison described for `record_array_elements` (7.4.3, quoted
there).
