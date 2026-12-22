# simb-defects-7: nested container elements and `$asserton` on gated clocks

Reduced cases of the simb-defects-7 items, run by
`tests/sim_feature_completion/ki_simb_defects_7.rs`. Every `.out` is the
output of an industry-standard simulator for the fixture of the same name. Each test fails before its item's change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

## 1. Patterns of queues of queues of records (`nested_record_patterns`)

`rq = '{'{'{8'h3, 4}}}` on `rec_t rq[$][$]` stopped with "container element
has no type descriptor": the temporary that builds each inner queue had no
record descriptor. It now takes the descriptor of the level it stands for.
The fixture covers whole, element and inner patterns, `push_back` and
`push_front` of a pattern, dynamic and associative outer levels, three levels
and a record with string and 66-bit members.

10.9 (L13549-13550): "An assignment pattern has no self-determined data type,
but can be used as one of the sides in an assignment-like context (see 10.8)
when the other side has a self-determined data type."

10.9.1 (L13645-13647): "The expressions shall match element for element, and
the braces shall match the array dimensions. Each expression item shall be
evaluated in the context of an assignment to the type of the corresponding
element in the array."
