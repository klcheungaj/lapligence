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

