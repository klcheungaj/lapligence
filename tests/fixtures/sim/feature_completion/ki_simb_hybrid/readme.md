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

