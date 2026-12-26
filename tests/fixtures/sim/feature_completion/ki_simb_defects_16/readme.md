# simb-defects-16: task-record and reverse-copy forms left open by simb-defects-15

Reduced cases run by `tests/sim_feature_completion/ki_simb_defects_16.rs`.
Every `.out` is the output of an industry-standard simulator for the fixture
of the same name, unless its section says the expected output follows the
clause instead. Each fixture failed before its change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

## Bit-select writes into cells of slot member arrays (`slot_member_bit_writes`)

A subroutine record or a class record property holds a member array of 16 or
more cells in one slot of its value. A bit-select or part-select write into
a packed member of one of its cells (`s.big[3].v[0] = 1'bx`,
`h.m.big[19].p.lo[k] = 1'b0`) was rejected as "cannot resolve base signal of
select", and a run-time index into a packed-array member
(`s.big[3].pa[k][3]`, also `s.pa[k][3]` of a plain member) as "runtime index
into a native record array member is not supported". The packed member of
the cell is now the root of the select, as a packed member of the record
itself already was.

The fixture writes constant and run-time bit-selects, part-selects and
indexed part-selects, members of a packed structure and elements of a packed
array member, cells of a two-level member array, a compound update and an
increment, in a static and an automatic task and through a class record
property, and an out-of-range bit-select and a partly out-of-range indexed
part-select. A 2-cell member array and a module record are the boundary.

11.5.1 (L15737-15740): "Bit-selects extract a particular bit from a vector,
packed array, packed structure, parameter, or concatenation. The bit can be
addressed using an expression that shall be evaluated in a self-determined
context. If the bit-select is out of the address bounds or the bit-select is
x or z, then the value returned by the reference shall be x."

11.5.1 (L15784-15788): "A part-select that addresses a range of bits that are
completely out of the address bounds of the vector, packed array, packed
structure, parameter or concatenation, or a part-select that is x or z shall
yield the value x when read and shall have no effect on the data stored when
written. Part-selects that are partially out of range shall, when read,
return x for the bits that are out of range and shall, when written, only
affect the bits that are in range."

7.4.6 (L8235-8237): "If an index expression is out of the address bounds or
if any bit in the address is X or Z, then the index shall be invalid. The
result of reading from an array with an invalid index shall return the
default uninitialized value for the array element type. Writing to an array
with an invalid index shall perform no operation."

## Run-time indices into member arrays of task records (`task_record_runtime_index`)

`%p` of a cell of a member array of a subroutine record or class record
property selected by a run-time index (`%p s.big[k - 4]`, `%p s.sm[k]`,
`$sformatf("%p", s.big[k])`) was rejected as "runtime index into a native
record array member is not supported", and so were whole-cell copies and
displays through a class record property (`e = h.m.big[k]`,
`h.m.big[k] = e`). A cell of records of integral members read into or written
from a record variable held as one packed value (`p = s.pb[k]`,
`s.pb[k] = p`, also `r.rows[i] = x` of a module record's 4-cell member array,
formerly `ki_audit/neg_record_rows_runtime_index`), or compared with one
(`s.pb[k] === p`, also at a constant index), was rejected as needing a
native record target or "record variables on both sides", or as "not
supported below 16 cells". The selected cell is now copied into a temporary
of its type before the statement, element by element under the index, as an
assignment of it to a record of native storage already was; a packed record
beside it is copied into such a temporary too. Members of a cell selected at
run time (`s.big[k].q.size()`, `s.big[k].s = "zz"`) already worked and are
covered here as well.

An index that selects no cell reads the default and writes nothing
(decision S07-D1, `lrm_decisions/S07-D1_member_array_invalid_index`): some
simulators stop the run with a fatal error at such a read or write of a
record array with queue members.

7.4.6 (L8213): "A single element of a packed or unpacked array can be
selected using an indexed name."

11.2.2 (L14174-14175): "Aggregate expressions can be copied in an
assignment, through a port, or as an argument to a subroutine. Aggregate
expressions can also be compared with equality or inequality operators."

21.2.1.7 (L36387-36388): "The %p format specifier may be used to print
aggregate expressions such as unpacked structures, arrays, and unions. For
unpacked structure data types, it shall print the value as an assignment
pattern with named elements."

## Record elements of nested containers as arguments (`nested_element_arguments`)

A record element of a nested dynamic array, queue or associative array of
dynamic arrays whose members are all integral (`f(dd[1][1])` with
`p_t dd[][]`) was rejected as an input actual with "nested container access
in tb requires a scalar value": such a record travels as one packed value,
and only an element of a one-level container read as its packed image. A
nested one now reads the same way, each member through the element's
indices. Records with queue or string members (`g(cd[1][2])`) already passed
as native values and are covered beside them. The reads of `dd[1][5]`, past
the inner array's end, and of `ad[6][0]`, under a missing key, give the
default, as an invalid index does (7.4.6 L8235-8237, quoted above).

13.5.1 (L19086-19087): "Pass by value is the default mechanism for passing
arguments to subroutines. This argument passing mechanism works by copying
each argument into the subroutine area."

## Member arrays of strings and integral cells in equalities (`task_record_member_array_equality`)

A whole member array of 16 or more strings or handles of a subroutine record
or class record property is held in one slot of the record, as one of
records is; in an equality (`s.sb == r.sb`, `h.m.sb == s.sb`) it was
rejected as an unsupported hierarchical reference, and beside a module
record's or a module's array of strings (`s.sb == ms.sb`, `s.sb == sarr`)
as needing record or array variables on both sides. It now compares as one
copy of its cells, as a member array of records does. A member array of
integral or real cells, held one leaf per cell, compared with a fixed-array
variable that is no record (`s.ib == iarr`, `h.ca == s.ib`, `s.ib == la` of
an automatic array, `s.rb == rarr`) was rejected as needing "record
variables on both sides"; the variable is now copied into a value of its
type, or read bit by bit when it is held as one packed value, and its cells
pair with the member's left to right, also when the ranges run in opposite
directions (`int idn[19:0]` beside `int iarr[20]`).

11.2.2 (L14177-14179): "If the two operands of a comparison operator are
aggregate expressions, they shall be of equivalent type as defined in 6.22.2.
Assignment compatibility of aggregate expressions is defined in 6.22.3 and,
for arrays, in 7.6."

7.6 (L8436-8437): "Assignment shall be done by assigning each element of the
source array to the corresponding element of the target array.
Correspondence between elements is determined by the left-to-right order of
elements in each array."

11.4.5 (L14794-14795): "For the logical equality and logical inequality
operators (== and !=), if, due to unknown or high-impedance bits in the
operands, the relation is ambiguous, then the result shall be a 1-bit
unknown value (x)."

## `%p` of task records with queue members in slots (`task_record_pattern_queues`)

`%p` of a whole subroutine record or class record property (`%p s`,
`%p h.m`) whose member array of 16 or more cells, held in one slot of the
record, has queue or dynamic-array members was rejected as "a record with a
queue, dynamic or associative member is not supported in this context", and
`%p` of such a member array alone (`%p s.big`, `%p h.m.big`, also of two
levels) as "its storage cannot be read as one value here": the arrays nested
in its cells have no storage of their own to read in place. Both now print
from a copy of the member array made where the argument is read, as `%p` of
one of its cells already did. The fixture prints through `$display`,
`$write` and `$sformatf`, in a static and an automatic task; a 2-cell member
array, a record without such a member array and a module record's member
array are the boundary.

21.2.1.7 (L36387-36388): "The %p format specifier may be used to print
aggregate expressions such as unpacked structures, arrays, and unions. For
unpacked structure data types, it shall print the value as an assignment
pattern with named elements."

21.2.1.7 (L36390, L36401): "For unpacked array data types, it shall print
the value as an assignment pattern which may include the use of index
labels."

## Containers from other fixed arrays of records and reals (`record_array_sources_to_container`)

A dynamic array or queue assigned from a fixed array of records of integral
members or of reals copied only from a whole module array variable. The
arrays of a static and an automatic task (`d = la`), constant slices
(`q = arr[1:2]`, `rq = r3[0:1]`), rows (`d = a2[1]`), a member array of a
module record (`d = s.m`, also of 20 cells) and concatenation items of
these kinds were rejected as "element copy of this unpacked array into a
dynamic array or queue ... is not supported", and a `new[]` initializer
that is no dynamic array (`d = new[3](arr)`, also of `int` cells) as
"dynamic-array new[] initializer ... must be a compatible dynamic array".
A row or constant slice is now stored from its first cell of the array's
storage, as a whole array is; the other sources are assigned to an array
of their shape first, and a `new[]` initializer is copied into a temporary
dynamic array after the size is evaluated. The fixture covers records with
4-state members, initializers that truncate and pad, and sources of 800
and 1000 cells. Slices at a run-time position of reals, and of record
arrays wider than the runtime's largest bit-stream, are still rejected
(`ki_audit/neg_real_array_to_queue`,
`ki_simb_defects_14/neg_dynamic_from_record_array`). Elements pair from
the left bound of a descending range (decision S07-D21); the
trusted commercial simulator rejects a slice as a `new[]` initializer, so
the fixture's initializers are whole arrays.

7.6 (L8436-8441): "Assignment shall be done by assigning each element of
the source array to the corresponding element of the target array.
Correspondence between elements is determined by the left-to-right order of
elements in each array. [...] If the target of the assignment is a queue or
dynamic array, it shall be resized to have the same number of elements as
the source expression and assignment shall then follow the same
left-to-right element correspondence as described above."

7.5.1 (L8345-8346): "The optional initialization expression is used to
initialize the dynamic array. When present, it shall be an array that is
assignment-compatible with the left-hand-side dynamic array."

7.5.1 (L8351-8353): "The size argument need not match the size of the
initialization array. When the initialization array’s size is greater, it
is truncated to match the size argument; when it is smaller, the
initialized array is padded with default values to attain the specified
size."
