# simb-defects-10: the remaining nested-element forms

Reduced cases run by `tests/sim_feature_completion/ki_simb_defects_10.rs`.
Every `.out` is the output of an industry-standard simulator for the fixture
of the same name, unless its section names an equivalent form instead. Each
fixture failed before its change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

## Alternatives of a conditional operator of queue type (`conditional_nested_arms`)

`t = c ? qq[5] : t`, an alternative naming a queue nested in a container
element whole (`qq[5]` of `int qq[int][$]`, `dq[0]` of `int dq[$][$]`,
`aq[k][2]` of `int aq[int][int][$]`), rejected with CODEGEN-001 ("resizable
container assignment ... from `qq[5]` is not supported"): a statement binds
an alias of such an element only where it reads the element whole, and an
alternative, which a skipped predicate does not evaluate, was never one.
Each alternative now binds the element where it is assigned, so a skipped
one neither locates the element nor calls its selector (`qq[pick5()]`), and
a selector reads what the predicate changed (`setk() ? aq[k][2] : t`); an
unknown predicate evaluates both and merges them element by element. The
case covers both alternatives, two levels, nested conditionals, a nested
element target, a missing associative entry (not created), a function
actual and result, a string-keyed element, a record element's queue member,
a loop and an item of a set (`5 inside {c ? dq[0] : t}`, which the former
`ki_audit/neg_inside_conditional_nested` rejected).

11.4.13 (L15366-15367): "If an expression in the list is an unpacked array,
its elements are traversed by descending into the array until reaching a
singular value."

11.4.11 (L15147-15148): "If cond_predicate is true, the operator returns the
value of the first expression without evaluating the second expression; if
false, it returns the value of the second expression without evaluating the
first expression."

11.4.11 (L15214-15216): "Otherwise, both the first expression and second
expression shall be evaluated, and their results shall be combined element
by element. If the elements match, the element is returned. If they do not
match, then the default-uninitialized value for that element’s type shall be
returned."

## An unpacked array member of a call result (`neg_call_result_member_array`)

`h.get().q.size()`, a queue member of the record a method returns selected
on the call result, failed with an unsupported-expression diagnostic that
named the frontend node kind; a select (`mk().q[0]`), a whole read
(`t = mk().q`), `%p`, a reduction method and `foreach` over such a member
failed with diagnostics that did not name the cause. The 2009 grammar has no
select of a call result: a member of one is an extension, which llg reads
only as a packed, real or string value (`mk().v`). Each of these forms now
rejects at the member with one diagnostic that says to assign the result to
a variable first; the industry-standard simulator rejects them too
("Referencing member of a structure returned by a function call is not
supported yet").

A.8.4 (L69083-69085, L69089): "primary ::= primary_literal | [ class_qualifier
| package_scope ] hierarchical_identifier select ... | function_subroutine_call"

A.8.2 (L68956, L68971): "method_call ::= method_call_root . method_call_body"
... "method_call_root ::= primary | implicit_class_handle"

## Spaces after fixed arrays of records by place (`pattern_member_arrays`)

`%p` printed one space after every non-empty fixed array of records holding
a string, a queue or a handle, and of fixed arrays of queues, wherever the
array was an element or a member (decision S24-D2): in
`'{m:'{e:'{'{k:0, t:""}, '{k:0, t:""}} , s:""}}`, an object whose record
property holds such an array, the industry-standard simulator prints no
space before `, s`. Its rule is the array's place: an element, or a member of
the printed value, of an element or of an object, has the space; a member of
a record that is itself a member of a record or an object does not (`hr.m.r.e`,
`rr.r.e`, `rf.r.fq`, a queue element's `r.e`). The walker and the
module-record template now track that place. The case prints such arrays in
module records, class properties, queue elements, fixed arrays of records and
`$sformatf`. Fixed arrays of records of integral members keep their space at
every place (known issue "Fixed arrays of integral records: space by
place").

21.2.1.7 (L36400-36402): "The use of white space is implementation
dependent; however the output shall be a legal interpretation of the
assignment pattern syntax (see 10.8)."
