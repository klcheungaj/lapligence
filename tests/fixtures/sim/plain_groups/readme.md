# Nets driven in parts with one driver per bit

`sim_plain_groups` runs these fixtures in both optimizer modes. A `wire`,
`tri`, `uwire` or `logic` net group whose every bit has exactly one strong,
undelayed continuous driver (an assignment of a slice, a port connection, a
gate, a generate iteration) and nothing that reads its drivers or strengths
is a plain group (`src/sim/codegen/lowering/plain_groups.rs`): it keeps its
`llg_net_t`, views and readers, but has no driver slot, and each driver
stores its bits into the resolved value (`llg_net_store`,
`src/sim/rt/scheduler/combinational.c`). The test counts the nets without a
driver slot in the generated model. Every expected output was checked
against the industry-standard simulator available.

6.6.1 L4768: "A wire net can be used for nets that are driven by a single gate
or continuous assignment." Table 6-2 (L4774-4777) resolves several drivers;
with one driver per bit each bit is that driver's value, 0, 1, x and z alike.
10.3 L12761-12762: "Continuous assignments shall drive values onto nets or
variables, both vector (packed) and scalar. This assignment shall occur
whenever the value of the right-hand side changes."

- `slices.sv`: disjoint parts from continuous assignments, child output
  ports, a generate loop and gates, x and z values, and a driver that turns
  its part off (z); readers are an assignment of the whole net, a child input
  port that reads a part through its view, and processes waiting on the nets.
  Every group is plain (7 of 7).
- `kept.sv`: two tri-state drivers of the same bits, a net read with `%v`
  (21.2.1.5), a part forced and released and a weak driver of one part keep
  their resolution beside a plain net (1 of 5). 10.6.2 L13397-13399: "A force
  procedural statement on a net shall override all drivers of the net [...]
  When released, the net shall immediately be assigned the value determined by
  the drivers of the net."
- `vpi_values.sv` and `vpi_values.c`: in a model that keeps the VPI catalog
  (`--vpi`, or a call of a user system task) a net driven in parts stays a
  `vpiNet` with one driver per part (no group of such a model is plain). A
  value put on it holds until one of its drivers changes, which resolves every
  bit again, not only the changed driver's part. 38.34 L64212-64215: "the
  value supplied overrides the resolved value of the net. This value shall
  remain in effect until one of the drivers of the net changes value. When this
  occurs, the net shall be reevaluated using the normal resolution
  algorithms." Nothing prints after the put in the same call, so the lines do
  not depend on when the put's value-change callback runs.
- `waves.sv`: a plain group and a child input port that reads part of it, in
  a dump the design starts (`--wave-tasks`) and in a `$monitor` report.

The order in which a plain group changes is decision SB-D6
([lrm_decisions](../../../../docs/lrm_decisions.md),
`lrm_decisions/SB-D6_net_parts_update_with_their_drivers.sv`).
