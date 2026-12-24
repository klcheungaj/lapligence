# simb-defects-8: container forms at nesting boundaries

Reduced cases run by `tests/sim_feature_completion/ki_simb_defects_8.rs`.
Every `.out` is the output of an industry-standard simulator for the fixture
of the same name, unless its section names an equivalent form instead. Each
fixture failed before its change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

## Equality of whole fixed-array elements (`whole_element_equality`)

`sq[0] == st` between a whole fixed-array element of a queue, dynamic or
associative array (string cells, also two-dimensional, handles, records,
queues, records with queue members, 4-state packed values) and a fixed-array
variable rejected with CODEGEN-009 "native record comparison ... needs record
variables on both sides". The variable is now copied into a value of the
element's type and the two compare leaf by leaf, in either order, for `==`,
`!=`, `===` and `!==`, in an `if` and a loop condition, and a missing element
compares as its default.

7.4.3 (L8095): "Equality operations on the array or slice of the array, e.g.,
A==B, A[i:j] != B[i:j]"

11.4.5 (L14794-14795): "For the logical equality and logical inequality
operators (== and !=), if, due to unknown or high-impedance bits in the
operands, the relation is ambiguous, then the result shall be a 1-bit unknown
value (x)."

7.8.6 (L8722-8723, L8733): "If an invalid index (i.e., 4-state expression has X's)
is used during a read operation or an attempt is made to read a nonexistent
entry, then a warning shall be issued; and the default initial value for the
array type shall be returned, as shown in Table 7-1."
