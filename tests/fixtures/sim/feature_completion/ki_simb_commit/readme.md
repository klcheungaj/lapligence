# simb-commit: nonblocking commits of registers nothing observes

Fixtures of the simb-commit task: the NBA region commits a nonblocking
shadow whose target has no wait-source row and no consumer outside one (no
clocking history, bound marker, sampled history, clock signal, sampled array
cell or value-scope cell) as a plain store, the rule combinational members
use for their stores: the compare, the copy and the consumers of every write
(asynchronous aborts, `$monitor`, waves), without a change record, row lookup
or publication. A force anywhere, a pending event-controlled assignment, a
value wider than 64 bits and a target with a row take the publishing commit
([suite](../../../../sim_feature_completion/ki_simb_commit.rs)). Line numbers
refer to `docs/specification/SystemVerilog-1800-2009.txt`.

`consumers.out` is the output of a trusted commercial simulator on the same
source, and llg prints the same lines before and after the change.

- 4.3 L3039-3040: "Every change in state of a net or variable in the system
  description being simulated is considered an update event."
- 4.6 L3443-3444: "Nonblocking assignment updates shall be performed in the
  order the statements were executed (see 10.4.2)."
- 9.4.2 L11767: "The execution of a procedural statement can be synchronized
  with a value change on a net or variable or the occurrence of a declared
  event."
- 9.4.3 L12032-12033: "The wait statement shall evaluate a condition; and, if
  it is false, the procedural statements following the wait statement shall
  remain blocked until that condition becomes true before continuing."
- 9.4.5 L12139-12140: "The repeat event control shall specify an
  intra-assignment delay of a specified number of occurrences of an event."
- 10.6.2 L13391-13393: "the variable shall not immediately change value and
  shall maintain its current value until the next procedural assignment to
  the variable is executed."
- 16.15.3 L26605-26607: "The pass statement specified in statement_or_null
  shall be executed once for each successful evaluation attempt of the
  underlying property_spec. The pass statement shall be executed in the
  Reactive region of the time step in which the corresponding evaluation
  attempt succeeds."
- 21.2.3 L36516-36518: "each time a variable or an expression in the argument
  list changes value—with the exception of the $time, $stime, or $realtime
  system functions—the entire argument list is displayed at the end of the
  time step".

## `consumers.sv`: consumers from the start and during the run

One clocked procedure updates seven registers and two arrays by nonblocking
assignments at every rising edge, so each keeps a shadow. `mirror` is read
by a continuous assignment, `slow` clocks a cover property, and a function
of `always_comb` reads the whole array `lanes`, whose cells are therefore
bound to its contents marker; these always publish. `count` and the cell
`cells[2]` gain waiters during the run (an event control, a level wait, the
rising edge of a bit, a cell's change) and lose them at their wakes, so their
commits publish while a waiter is armed and are plain stores before and
after. `quiet` and `div` are read only by the final `$display`. A `$monitor`
of another variable starts at 44 ns; an event-controlled nonblocking
assignment issued at 87 ns waits for three rising edges, during which every
commit publishes; `flag` is forced at 191 ns, after which every commit
publishes. The suite also dumps the run: the default dump records
each committed value of `div`, a plain store, at its edge. With `--vpi` the
model keeps every queued record and prints the same.
