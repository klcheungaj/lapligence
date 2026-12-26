# simb-defects-15: record forms left open by simb-defects-14

Reduced cases run by `tests/sim_feature_completion/ki_simb_defects_15.rs`.
Every `.out` is the output of an industry-standard simulator for the fixture
of the same name, unless its section says the expected output follows the
clause instead. Each fixture failed before its change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

## Member arrays of subroutine records and class record properties (`task_record_member_arrays`)

A subroutine record (a static or automatic task's `m_t r, s`) and a class
record property (`h.m`) hold a member array of 16 or more cells in one slot
of their value. When the element type has queue, dynamic or associative
members, an element of such an array was read whole only as a `ref` actual
or a whole assignment operand: `%p` of `s.big[4]` or `h.m.big[4]` and
`s.big[4] == r.big[4]` were rejected ("is supported only through a `ref`
formal bound to the element ..."), and a whole member array in a comparison
(`s.big == r.big`, `h.m.big == g.m.big`, `s.big == ms.big` with a module
record `ms`) was rejected as an unsupported hierarchical reference or as
needing "record variables on both sides". An element read by an equality or
printed by an immediate display or string-format task is now read from a copy
of each array nested in it, made before the expression; a whole member array
compares as one copy of its cells with the other side's array, element by
element. Module records already supported these forms.

The fixture prints elements of 20-cell member arrays in a static and an
automatic task, also through `$sformatf` and `$write`, and compares elements
selected by constant and run-time indices, also in an `if` condition;
compares elements with X bits and
string members under `==`, `!=`, `===` and `!==`; compares a row and the whole
of a two-dimensional member array, elements and arrays whose element type
has dynamic and associative members, and whole member arrays with each
other, with a module record's member array and with fixed-array variables
of a module, a task and a class. A 15-cell member array, which is not held in
one slot, is the boundary. The `%p` lines print only `int` members, which
every simulator prints in decimal (decision S24-D2 covers packed vector
members).

`task_record_slot_comparisons` covers the same whole-array comparisons when
the element type has only integral members, which were rejected the same
way: in conditions, assignments and displays, with each other, with a module
record's and a class record property's member array, and with a fixed-array
variable on either side, whose packed cell images are copied into a
container of the member array's type. An X or Z bit gives an unknown `==`
unless another cell differs in a known bit.

11.2.2 (L14174-14175): "Aggregate expressions can be copied in an
assignment, through a port, or as an argument to a subroutine. Aggregate
expressions can also be compared with equality or inequality operators."

11.2.2 (L14177-14179): "If the two operands of a comparison operator are
aggregate expressions, they shall be of equivalent type as defined in 6.22.2.
Assignment compatibility of aggregate expressions is defined in 6.22.3 and,
for arrays, in 7.6."

11.4.5 (L14794-14795): "For the logical equality and logical inequality
operators (== and !=), if, due to unknown or high-impedance bits in the
operands, the relation is ambiguous, then the result shall be a 1-bit
unknown value (x)."

21.2.1.7 (L36387-36388): "The %p format specifier may be used to print
aggregate expressions such as unpacked structures, arrays, and unions. For
unpacked structure data types, it shall print the value as an assignment
pattern with named elements."

## Dynamic arrays and queues from fixed arrays (`record_array_to_container`)

`d = arr` with `p_t arr[3]` of records of integral members and `p_t d[]`, and
`rq = r2` with `real r2[2]` and `real rq[$]`, were rejected as "element copy
of this unpacked array into a dynamic array or queue ... is not supported":
a module array of such records holds each cell as one packed image, and a
real array holds reals, while the container holds record or real values. The
cells now fill a lexical value of the array's type, which the destination
then takes whole: three statements for any size. The fixture copies arrays
of records with signed, four-state and packed-structure members and of
reals and shortreals into dynamic arrays and queues of a module, a class and
a task, a queue with a bound, a declaration initializer, a dynamic-array
formal and elements of nested containers, from a one-cell and a
thousand-cell array, and back into a fixed array, and checks that the
destination stays independent of the array. `record_array_to_container_nba`
writes them nonblocking (decision S07-D5; its output is llg's, since some
simulators reject nonblocking writes to dynamic arrays).

A fixed array of integral records local to a procedural block or subroutine
(`d = la`), and a row or constant slice of a fixed array of such records or
reals (`q = arr[1:2]`), copy since simb-defects-16 (`ki_simb_defects_16`);
slices at a run-time position of some of them are still rejected
(`ki_simb_defects_14/neg_dynamic_from_record_array`,
`ki_audit/neg_real_array_to_queue`).
How elements pair on a descending range is decision S07-D21.

7.6 (L8421-8424): "A fixed-size unpacked array, dynamic array or queue, or a
slice of such an array, shall be assignment compatible with any other such
array or slice if all the following conditions are satisfied: — The element
types of source and target shall be equivalent."

7.6 (L8436-8441): "Assignment shall be done by assigning each element of the
source array to the corresponding element of the target array. ... If the
target of the assignment is a queue or dynamic array, it shall be resized to
have the same number of elements as the source expression and assignment
shall then follow the same left-to-right element correspondence as described
above."
