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

## Slices of nested queues as sources (`nested_queue_slices`)

`t = qq[0][1:2]`, a slice of a queue nested in a container element, rejected
as an assignment source ("resizable container assignment ... is not
supported"): the statement bound no alias for the element under a slice. It
now binds the nested queue once, as for a whole read, and the slice reads
it, into a queue, a concatenation, a string-keyed element, a nested element
written whole or an `inside` set (`sim_019/neg_inside_nested_slice`, which
rejected that form, is removed). A queue slice into a dynamic array (`d = q[1:2]`, and the
dynamic temporary a whole nested-element write fills) also rejected; it is
now an element copy through a queue temporary.

7.6 (L8421-8423): "A fixed-size unpacked array, dynamic array or queue, or a
slice of such an array, shall be assignment compatible with any other such
array or slice if all the following conditions are satisfied:"

7.6 (L8439-8441): "If the target of the assignment is a queue or dynamic
array, it shall be resized to have the same number of elements as the source
expression and assignment shall then follow the same left-to-right element
correspondence as described above."

7.10.1 (L9040-9041): "Q[ a : b ] where a < 0 is the same as Q[ 0 : b ]." and
"Q[ a : b ] where b > $ is the same as Q[ a : $ ]."

11.4.13 (L15365-15367): "If an expression in the list is an unpacked array,
its elements are traversed by descending into the array until reaching a
singular value."

## Selects inside record member cells (`record_member_cells`)

`r.m[0][k]` on a member `int m[2][int]` of a record variable, and
`r.q[1][0]` on `int q[2][$]`, rejected with "llg cannot resolve its array
base", while methods and whole reads of `r.m[0]` worked: a cell of such a
member is a container of its own, but a flattened select below it found no
container. Such a cell is now the container the select's outer index
selects, as a bound nested element is, for reads, writes, compound writes and
`$`, also in a nested record member, a two-dimensional member array and a
subroutine's local record.

7.2 (L7649-7650): "A structure represents a collection of data types that can
be referenced as a whole, or the individual data types that make up the
structure can be referenced by name."

7.4.2 (L8053-8054): "Unpacked arrays can be made of any data type. Arrays
whose elements are themselves arrays are declared as multidimensional arrays
(see 7.4.5)."

## Ambiguous conditionals of records with container members (`record_container_merge`)

`t = c ? r : s` with an ambiguous `c`, on records holding queue, dynamic or
associative members, emptied each such member whose arms differed, while a
whole container operand merges element by element (decision R05-D2). Each
member now merges the same way: positions to the larger size, keys to their
union, an element only one arm has merging with the element default, also
for queue-element and call arms, a target that is an arm, nested containers,
a fixed member array of containers and a record member (decision R05-D1,
changed). Integral elements of the case differ in every bit where they
differ, as R05-D2 leaves differing elements to their default; integral keys
are printed by hand, as `%p` spells them differently (decision S24-D2).

11.4.11 (L15214-15216): "Otherwise, both the first expression and second
expression shall be evaluated, and their results shall be combined element by
element. If the elements match, the element is returned. If they do not
match, then the default-uninitialized value for that element's type shall be
returned."

## Selects four levels deep (`four_level_selects`)

`v1[k][i][j][x]` on `int v1[int][2][$][int]` (and `int v2[$][2][int][int]`)
rejected with "llg cannot resolve its array base", and `v3[k][j][i][x]` on
`int v3[int][int][2][$]` (and `int v4[$][int][2][int]`) with "queue or
dynamic-array member ... of a container record element is only supported in
assignment, call and system-task statements": a statement bound the
containers below its first aliases only when the first level was a nested
element, and never bound the members of elements of an alias. It now binds
each level the select crosses, outermost first, before the statement, for
writes, compound writes, reads, methods and whole writes, with run-time,
constant and string indices.

7.4.5 (L8122-8124): "A multidimensional array is an array of arrays.
Multidimensional arrays can be declared by including multiple dimensions in
a single declaration. The dimensions preceding the identifier set the packed
dimensions. The dimensions following the identifier set the unpacked
dimensions."

## `foreach` levels below a called selection (`foreach_called_levels`)

`foreach (a3[f()][k, j])` evaluated `f()` at the key steps of the first
level only: a deeper level walked the alias the level above bound, and an
indexed level below a keyed one sized it through that alias (3 calls where
the trusted commercial simulator makes 8), and a string key that calls a
function (`foreach (sq[s()][k])`) was evaluated once for the whole loop.
Each level now binds the
selection again, through the levels above it, at each of its own key steps
and bound tests (decision S12-D1): keyed, indexed and string-keyed levels,
three keyed levels, a computed handle, and a body that grows or shrinks the
level it walks. Each `first`, `next` and size test calls `f` once, so
`a3[f()][k, j]` with keys 1 (two entries) and 3 (one entry) calls it
3 + 3 + 2 = 8 times.

12.7.3 (L18185-18186): the loop "is similar to a repeat-loop that uses the
array bounds to specify the repeat count instead of an expression"; the text
does not say how often the array expression is evaluated.

## Copies of containers nested three levels deep (`nested_container_copies`)

Found while writing `foreach_called_levels`: `b3 = a3` on two variables
`int a3[int][int][int], b3[int][int][int]` aborted at run time with
"incompatible recursive associative-array types", and `r3 = q3` on
`int q3[$][$][$]` with "incompatible recursive queue assignment source". A
nested container's run-time identity is its element type's, and the
`int [int]` inside each declaration is a type of its own, so the run-time
check refused what the generator had accepted. It now compares the element
types when the identities differ: whole copies of associative arrays,
queues and string-keyed arrays of queues, a pushed element, a class
property, a formal and a result, and equality.

7.6 (L8424): "The element types of source and target shall be equivalent."

7.6 (L8428-8430): "Here element refers to elements of the slowest-varying
array dimension. These elements may themselves be of some unpacked array
type. Consequently, for two arrays to be assignment compatible it is
necessary (but not sufficient) that they have the same number of unpacked
dimensions."

## `%p` spacing of nested fixed arrays (`pattern_spacing`)

A fixed array whose elements are queues, dynamic or associative arrays, or
records holding a string, a handle or a container, printed no space after
its closing brace anywhere; the trusted commercial simulator prints one
where such an array is an element of a container, an element of a record
array or a member of a record or class, and after each inner row of a
fixed array of containers, but not after the printed value itself (decision
S24-D2, changed). The walker now tells the printed value from what it
holds, and a record whose pattern llg writes as a template marks its member
holes as members. Fixed arrays of integral values, strings, enums and
handles keep their spacing. Integral keys are avoided (`%p` spells them
differently, decision S24-D2).

21.2.1.7 (L36402-36404): "The use of white space is implementation
dependent; however the output shall be a legal interpretation of the
assignment pattern syntax (see 10.8)."
