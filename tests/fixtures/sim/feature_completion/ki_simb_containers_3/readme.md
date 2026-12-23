# simb-containers-3: associative arrays in fixed levels, fixed-array variables and nested queues

Reduced cases run by `tests/sim_feature_completion/ki_simb_containers_3.rs`.
Every `.out` is the output of an industry-standard simulator for the fixture
of the same name, unless its section names an equivalent form instead. Each
fixture failed before its change. Clause lines are from
`docs/specification/SystemVerilog-1800-2009.txt`.

## 1. Associative arrays in a fixed level of an element

`xfa_level_mixes`, `xfa_record_members`, `xfa_methods`, `xfa_member_nba`,
`xfa_member_refs`.

An associative array in a fixed array inside a container element (the level
mixes AFA, DFA and QFA, `int v[int][2][int]`), or an associative member of a
record element (also in a member array, `int m[2][int]`), rejected with "the
element value has no nested associative form". It is now the nested
associative array the element holds, and whole-element reads, writes,
pushes, pops, patterns, function results and inputs, `ref` actuals and
nonblocking member writes move it with the element, with its entries and its
`default:` value. A record `ref` formal bound to such an element mirrors its
associative members as it mirrors queue members, so a change through either
name is seen at once. `xfa_level_mixes` holds the three mixes of
`ki_simb_defects_7/level_mixes` (whole reads and writes with constant and
run-time indices, selects, updates, sizes) for a 16-bit and a string element.

`xfa_member_nba` writes whole associative members of a run-time record cell
with nonblocking assignments, which llg takes by decision S07-D5. The
industry-standard simulator rejects a dynamic type in a nonblocking
assignment, so `xfa_member_nba.out` is its output of the equivalent design
with the sources copied first and blocking writes at the same time. It also
rejects a selected element as a `ref` actual, so `xfa_member_refs.out` is its
output of the same processes on record variables (`r0`, `r1`) in place of
`rq[0]` and `ra["a"]`.

13.5.2 (L19138-19141): "When the argument is passed by reference, both the
caller and the subroutine share the same representation of the argument;
therefore, any changes made to the argument, within either the caller or the
subroutine, shall be visible to each other. The semantics of assignments to
variables passed by reference is that changes are seen outside the subroutine
immediately (before the subroutine returns)."

7.9.9 (L8936-8941): "Associative arrays can be assigned only to another
associative array of a compatible type and with the same index type. [...]
Assigning an associative array to another associative array causes the
target array to be cleared of any existing entries, and then each entry in the
source array is copied into the target array."

7.9.11 (L8967-8968): "If a default value is specified, then reading a
nonexistent element shall yield the specified default value, and no warning
shall be issued."

7.4.2 (L8053-8055): "Unpacked arrays can be made of any data type. Arrays
whose elements are themselves arrays are declared as multidimensional arrays
(see 7.4.5)."

## 2. `$` of a nested queue (`nested_queue_end`, `neg_nested_end_effects`)

`qq[0][$]` on `int qq[$][$]` rejected ("unsupported expression ...
Unbounded"), read or written. A `$` in the index of a queue nested in an
element is now that queue's last index, at any level, below integral and
string keys, in a fixed-array variable of queues and with `$+1` appending.

`neg_nested_end_effects`: the size of the nested queue needs its selection
again, so a selection with side effects (`qq[f()][$]`) rejects with its
location. The industry-standard simulator evaluates `f()` twice there
(prints `3 2`); the text is silent on the count.

7.10 (L8977-8978): "Each element in a queue is identified by an ordinal number
that represents its position within the queue, with 0 representing the
first, and $ representing the last."

7.10.1 (L9045-9047): "An invalid index (i.e., a 4-state expression with X's or
Z's, or a value that lies outside 0...$+1) shall cause a write operation to
be ignored and a run-time warning to be issued; however, writing to Q[$+1] is
legal."

## 3. Queue methods as statements (`nested_pop_statements`)

`void'(qq.pop_back())` on a queue of queues rejected ("unsupported object
method receiver"), as did a pop as a statement of a queue of associative
arrays, records, fixed arrays and string queues, and `size()`, `sum()`,
`num()` and `exists()` called as statements (`void'(qq[0].size())`). A pop
now removes the element, an empty queue stays empty without a warning or a
stop (also for `x = qq.pop_back()`, which stopped with an index-check error
on an empty queue of queues), and a query evaluates its value and drops it.

7.10.2.4 (L9111): "The pop_front() method removes and returns the first
element of the queue."

7.10.2.5 (L9129): "The pop_back() method removes and returns the last element
of the queue."

13.4.1 (L18828-18830): "Calling a nonvoid function as if it has no return
value shall be legal, but shall issue a warning. The function can be used as
a statement and the return value discarded without a warning by casting the
function call to the void type."

## 4. Fixed-array variables to and from elements

`fixed_view_elements`, `xfa_whole_elements`, `xfa_deep_calls`, `xfa_defaults`.

`t = afq[3]`, `afq[4] = t`, `dq.push_back(t)`, `t = dq.pop_back()` and
`dq = '{t, afq[3]}` with `int t[2][$]` and `int afq[int][2][$]` rejected ("copy
it cell by cell", "no record source"), and so did the same forms for fixed
arrays of associative arrays, strings, records and class handles, a
two-dimensional fixed array of queues, and a call result stored into an
element (`vq[0] = make(30)` in `xfa_deep_calls`). The cells now move between
the variable and the element in one step. `%p` of a whole element that is a
fixed array of queues (`afq[3]`) rejected ("its storage cannot be read as
one value here"); it is copied before the statement and printed.
`xfa_whole_elements` and `xfa_deep_calls` copy, push, pop and compare AFA, DFA
and QFA elements through such variables and function results, and
`xfa_defaults` checks that a `default:` survives element copies, pushes, pops
and copies to and from fixed-array variables, string-keyed too.

7.6 (L8421-8425): "A fixed-size unpacked array, dynamic array or queue, or a
slice of such an array, shall be assignment compatible with any other such
array or slice if all the following conditions are satisfied: — The element
types of source and target shall be equivalent. — If the target is a
fixed-size array or a slice, the source array shall have the same number of
elements as the target."

7.6 (L8436-8437): "Assignment shall be done by assigning each element of the
source array to the corresponding element of the target array."

21.2.1.7 (L36387-36388, L36390, L36402-36403): "The %p format specifier may be used to
print aggregate expressions such as unpacked structures, arrays, and unions.
[...] For unpacked array data types, it shall print the value as an assignment
pattern which may include the use of index labels. The use of white space is
implementation dependent".
