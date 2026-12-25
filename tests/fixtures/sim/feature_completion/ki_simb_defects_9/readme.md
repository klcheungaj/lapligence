# simb-defects-9: nested elements and the remaining container forms

Reduced cases run by `tests/sim_feature_completion/ki_simb_defects_9.rs`.
Every `.out` is the output of an industry-standard simulator for the fixture
of the same name, unless its section names an equivalent form instead. Each
fixture failed before its change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`. The order in which nested
elements are selected after a call is decision EO-D4
(`lrm_decisions/EO-D4_nested_element_selectors`).

## Results and `ref` actuals of equivalent container types (`equivalent_container_results`)

`r3 = grow(q3)` with a result of type `typedef int q3_t[$][$][$]` assigned to
a separately declared `int r3[$][$][$]` rejected with CODEGEN-003 ("must be
assigned to a container of the same type"): the storage check compared the
nested element types by declaration, and each declaration of `int [$][$]`
has its own. Element types are now compared by type equivalence, also for a
`ref` or `const ref` actual: nested queues, dynamic and associative arrays by
kind, index type and element type, fixed arrays by size in each dimension,
packed values by width, signedness and state, records and handles by type. A
result whose nested queue bound differs from the target's goes through a
temporary of the result's type. A `ref` actual whose nested queue bound
differs from the formal's still rejects: the formal would alias storage of
another bound.

6.22.2 (L7106): "a) If two types match, they are equivalent."

6.22.2 (L7134-7135): "d) Unpacked fixed-size array types are equivalent if
they have equivalent element types and equal size; the actual range bounds
may differ."

6.22.2 (L7144-7146): "e) Dynamic array, associative array and queue types
are equivalent if they are the same kind of array (dynamic, associative, or
queue), have equivalent index types (for associative arrays), and have
equivalent element types."

7.6 (L8424): "The element types of source and target shall be equivalent."

7.9.9 (L8936-8937): "Associative arrays can be assigned only to another
associative array of a compatible type and with the same index type."

13.5.2 (L19105): "Arguments passed by reference shall be matched with
equivalent data types (see 6.22.2)."

## `%p` of queue slices and other container values (`container_value_patterns`)

`$display("%p", t[1:2])`, a slice of a queue at top level or of a queue
nested in an element, and a function result of a queue or associative type
rejected with CODEGEN-001 ("only a whole queue, dynamic or associative array
variable can be printed"), and so did an array nested in an element printed
by `$sformatf`, `$sformat` or `$swrite` (only display tasks bound it). Such a
value is now built into a temporary of its type: before the statement when
it has no side effects, as the industry-standard simulator reads a slice
before a call to its left (`$display("%0d %p", g(), t[k:k+1])` prints
`t[0:1]`), and in place otherwise (a call result, an operand of a
condition); a nested element printed into a string binds its alias as a
display task does. A system task's output argument (the destination of
`$swrite`, `$sformat`) is written after it reads its other arguments, so no
use of them follows its effect. The industry-standard simulator rejects a
slice as an argument of `$strobe`; llg builds it when the report prints.

21.2.1.7 (L36387, L36390, L36398): "The %p format specifier may be used to
print aggregate expressions such as unpacked structures, arrays, and unions."
and "For unpacked array data types, it shall print the value as an assignment
pattern which may include the use of index labels."

7.10.1 (L9034-9035): "Q[ a : b ] yields a queue with b - a + 1 elements." and
"If a > b, then Q[a:b] yields the empty queue {}."

## `foreach` four levels deep (`foreach_four_levels`, `neg_foreach_called_four_levels`)

`foreach (v1[5][1][0][k])` on `int v1[int][2][$][int]`, a container selected
inside a queue that a fixed level of an associative element holds, rejected
with "`foreach` over an element of `v1` ... is not supported for this
element": the loop staged its array only when the select itself named a
nested element or a member of an element. A select below such a level now
stages every level it crosses, as a statement does, and the loop walks the
innermost alias: constant and run-time selectors, string keys, a fixed level
below a nested associative level (`v3[1][2][1][i]`), a body that writes the
walked elements, and two loop variables over a member (`v1[5][1][i, k]`). A
selection below such a level that calls a function (`v1[f()][1][0][k]`)
rejects with a located diagnostic (`neg_foreach_called_four_levels`): each
key step evaluates it again (decision S12-D1), which the bound levels do not.

12.7.3 (L18183-18186): "The foreach-loop construct specifies iteration over
the elements of an array. Its argument is an identifier that designates any
type of array followed by a comma-separated list of loop variables enclosed
in square brackets. Each loop variable corresponds to one of the dimensions
of the array."

12.7.3 (L18209-18210): "Loop variables may be omitted to indicate no
iteration over that dimension of the array"

## Class properties of records with container members (`class_record_containers`)

An instance class property of a record type with a queue, dynamic or
associative member (`rq_t m;` in a class) rejected at its declaration with
"class property ... of a record type with queue, dynamic or associative
members is not supported (SIM-011)" (formerly
`sim_011/neg_record_container_property`). Such a property is now one record
value per object, as one with string, real or handle members is, and each
container member is a companion container held in a field of the object
after the value's: the object creates, copies (`new h`, a shallow copy that
copies these members as values) and frees them with the value, an explicit
handle reads them through the same handle, and `%p` of the object prints
them where the walk reaches their slots. The case covers members used
through a handle, `this` and inside methods (`foreach`, methods, element
writes, `++`, `==` with a queue), nested records and their member arrays
(`x.m.e[1].q[0] = 6`), whole-record copies in both directions, value, `ref`
and result transfers, two handles of one object, a derived class, a wait on
a member, and `%p` of the property and of the object, with nested queues
whose empty inner queues precede another member. A member of an element of
a subroutine record's member array (`p.e[1].q[0] = 5` on an automatic
record) rejected with "llg cannot resolve its array base" and now resolves
to its companion too. VPI lists such a property without members (see
`docs/known_issues.md`).

7.2 (L7649-7652): "A structure represents a collection of data types that
can be referenced as a whole, or the individual data types that make up the
structure can be referenced by name. ... Unpacked structures can contain any
data type."

8.5 (L9715): "The data fields of an object can be used by qualifying class
property names with an instance name."

8.11 (L9985-9987): "This is known as a shallow copy. All of the variables are
copied across integers, strings, instance handles, etc. Objects, however, are
not copied, only their handles"

## `$cast` into a nested element (`cast_nested_destination`)

After `container_value_patterns`, the evaluation-order walk visited a system
task's outputs (the destination the frontend wraps in an assignment) after
its other arguments, so `$cast(nest["a"][k], mk(7, 2))` on
`der nest[string][int]` took the destination for a use after the call of
`mk` and rejected it ("an array nested in a container element that a call
or assignment operator of the statement precedes ..."), although it had
worked (`ki_uvm_cast/element_targets`). The industry-standard simulator
locates the destination before the source's call: `mk` changes `k` from 1
to 2 and the cast writes `nest["a"][1]`. The walk now visits each output in
argument order, without the wrapper's effect, and marks the write after the
task's other arguments, so the destination is staged before the statement
as before; `$swrite` still reads a nested element before writing its
destination. The case covers `$display`, `void'`, an `if` condition and a
nested queue destination.

6.24.2 (L7424, L7426): "The dest_var is the variable to which the assignment
is made." and "The source_exp is the expression that is to be assigned to
the destination variable."
