# simb-defects-5: select dimensions in the lint, the force gate, missing keys

Reduced cases, one group per item. Every `.out` file is the output of an
industry-standard simulator on the same source. Positive sources run through
the public CLI in both optimizer modes
([suite](../../../../sim_feature_completion/ki_simb_defects_5.rs)). Line
numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

## 1. Each index of a select reaches its own dimension (`out-of-range-select`)

`b = laq[9][0]` on `logic [7:0] laq[int][$]` warned "bit select index 9 is
outside declared bounds [7:0]": the rule took the dimensions it checks from
the declaration's leading fixed dimensions only, so the key of an
associative array, an index of a queue or dynamic array, or an index past a
container dimension was checked as a bit of the packed element, and a slice
of an unpacked dimension as a part select of it. The rule now walks the
declaration's type through every fixed, dynamic, associative and queue
dimension; only fixed dimensions and the packed element have bounds to
check. `container_select_lint.sv` selects through associative and fixed arrays of
queues, a queue and a dynamic array of fixed arrays, a dynamic array, a
string-keyed array and queue and fixed-array slices with constant indices
beyond the packed range, and runs with `-Werror`, so any finding of the rule
stops it (before the change: twelve). The rule's unit tests cover the mixes
llg does not compile yet, such as `afq[int][2][$]`.

- 7.4.5 L8146-8147: "When referenced, the packed dimensions ([3:0], [7:0])
  follow the unpacked dimensions ([1:10])."
- 7.4.6 L8235-8236: "If an index expression is out of the address bounds or
  if any bit in the address is X or Z, then the index shall be invalid."

## 2. The plain-store gate reopens after a release

The rule that lets a combinational member's store and a nonblocking commit be
a plain store tested the size of the force table, which only grows: after the
first `force` of a run every such store took the publishing path, even once
every force was released. It now tests the number of active forces.
`force_released_gate.sv` forces and releases at time 0, then forces and
releases a register, a combinational output, a net and a real variable while
the clock commits and the combinational logic stores around them; the output
is the same before and after the change.

- 10.6.2 L13388-13393: "A force statement to a variable shall override a
  procedural assignment, continuous assignment or an assign procedural
  continuous assignment to the variable until a release procedural statement
  is executed on the variable. When released, then if the variable is not
  driven by a continuous assignment and does not currently have an active
  assign procedural continuous assignment, the variable shall not immediately
  change value and shall maintain its current value until the next procedural
  assignment to the variable is executed."
- 10.6.2 L13397-13399: "A force procedural statement on a net shall override
  all drivers of the net—gate outputs, module outputs, and continuous
  assignments—until a release procedural statement is executed on the net.
  When released, the net shall immediately be assigned the value determined
  by the drivers of the net."

## 3. An element read through a missing key reads the array's default

`b = lq[9][0]` on `logic [7:0] lq[int][$]` without an entry at key 9 gave a
1-bit 0 and no warning: the nested getters followed the key to no entry and
fell back to a value of no type, without the read of a nonexistent entry
that a one-level read reports. An element read through an invalid or
missing key now reads the array's default value as the one-level read
does: with no `default:` key, the default of the element type (an empty
queue, whose element `[0]` is the default of `logic [7:0]`), with the same
warning. `missing_key_nested_reads.sv` reads through missing integral and
string keys, the whole missing entry and a one-level read; each of the five
reads warns (the warnings are llg's; the reference run prints none).
A `default:` key whose value is a container is not supported yet
(`docs/known_issues.md`), so no case sets one.

- 7.8.6 L8722-8723, L8735-8736: "If an invalid index (i.e., 4-state
  expression has X's) is used during a read operation or an attempt is made
  to read a nonexistent entry, then a warning shall be issued; and the
  default initial value for the array type shall be returned, as shown in
  Table 7-1. A user specified default shall not issue a warning and returns
  the value specified in 7.9.11."
- 7.9.11 L8967-8968: "If a default value is specified, then reading a
  nonexistent element shall yield the specified default value, and no
  warning shall be issued."
