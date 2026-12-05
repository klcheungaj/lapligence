# simb-hybrid: cycle logic inside the event-driven kernel

Fixtures of the mechanisms the simb-hybrid task added to the event-driven
kernel: each source runs through the public CLI in both optimizer modes
([suite](../../../../sim_feature_completion/ki_simb_hybrid.rs)). Every `.out`
file is the output of a trusted commercial simulator on the same source.
Line numbers refer to `docs/specification/SystemVerilog-1800-2009.txt`.

## `queue_front_pops.sv`: front pops without moving the elements

A front pop leaves its slot before the elements instead of moving every
element down one slot (`src/sim/rt/container/queues.c`), and the elements
move back to the start of their block only when the queue needs room at its
end. The source uses queues as FIFOs and after front pops: a stream of two
pushes and one pop per step, a drain, pushes at both ends, an insert and a
delete by index, element writes, `sort`, `reverse`, a copy, `delete()`, a
bounded queue filled past its bound after front pops (the push beyond the
bound is discarded with a warning), and pops of an emptied queue.

- 7.10.2.4 L9111: "The pop_front() method removes and returns the first
  element of the queue."
- 7.10.5 L9214-9217: "A bounded queue shall not have an element whose index
  is higher than the queue’s declared upper bound. Operations on bounded
  queues shall behave exactly as if the queue were unbounded except that if,
  after any operation that writes to a bounded queue variable, that variable
  has any elements beyond its bound, then all such out-of-bounds elements
  shall be discarded and a warning shall be issued."

## `case_dispatch.sv`: constant items picked by value

A case, casez or casex statement whose items are all constants of the
selector's width (1 to 64 bits) without X or Z bits picks its item through a
C `switch` on the selector's value when the selector has no X or Z bit, and
through the compares in item order otherwise (`case_dispatch` in
`src/sim/emit_c/owned/statements.rs`); the picked item's statements run once,
outside every C `switch`. With known item values, a wildcard bit can only be
an X or Z bit of the selector, so a known selector matches exactly the items
equal to it, and the first one wins. The source covers a lookup table, items
naming one value twice and several values per item, a default between items,
X and Z selectors of each kind, signed, 1-bit and 64-bit selectors, a
computed selector, `break` and `continue` in items of a case in a loop, and an
item that waits.

- 12.5 L17489-17493: "The case_expression shall be evaluated exactly once and
  before any of the case_item_expressions. The case_item_expressions shall be
  evaluated and then compared in the exact order in which they appear. If
  there is a default case_item, it is ignored during this linear search.
  During the linear search, if one of the case_item_expressions matches the
  case_expression, then the statement associated with that case_item shall
  be executed, and the linear search shall terminate."
- 12.5.1 L17556-17558: "Do-not-care values (z values for casez, z and x
  values for casex) in any bit of either the case_expression or the
  case_items shall be treated as do-not-care conditions during the
  comparison, and that bit position shall not be considered."
