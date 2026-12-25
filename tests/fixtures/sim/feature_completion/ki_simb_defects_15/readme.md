# simb-defects-15: record forms left open by simb-defects-14

Reduced cases run by `tests/sim_feature_completion/ki_simb_defects_15.rs`.
Every `.out` is the output of an industry-standard simulator for the fixture
of the same name, unless its section says the expected output follows the
clause instead. Each fixture failed before its change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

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
(`d = la`, `ki_simb_defects_14/neg_dynamic_from_record_array`), and a row or
slice of a fixed array of such records or reals (`q = arr[1:2]`,
`ki_audit/neg_real_array_to_queue`), are still rejected as not supported.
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
