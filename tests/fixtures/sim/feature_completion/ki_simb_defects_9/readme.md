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
