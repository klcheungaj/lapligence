# Nets driven in parts with one driver per bit

`sim_plain_groups` runs these fixtures in both optimizer modes. A `wire`,
`tri`, `uwire` or `logic` net group whose every bit has exactly one strong,
undelayed continuous driver (an assignment of a slice, a port connection, a
gate, a generate iteration) and nothing that reads its drivers or strengths
is a plain group (`src/sim/codegen/lowering/plain_groups.rs`): it keeps its
`llg_net_t`, views and readers, but has no driver slot, and each driver
stores its bits into the resolved value (`llg_net_store_bits`,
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
- `part_drivers.sv`: parts of 1 to 64 bits that child instances and generate
  blocks store at their own positions (`+:` and `-:` indexed part selects, bit
  selects) and constant parts, inside one word of the net or across two, in
  nets of 8, 33, 65, 70, 99 and 300 bits, with x and z values entering and
  leaving; readers are slice views of 5 and 64 bits, an assignment and
  waiting processes. Every group is plain (21 of 21). 11.5.1 L15773-15775:
  "The msb_base_expr and lsb_base_expr shall be integer expressions, and the
  width_expr shall be a positive constant integer expression. [...] The
  lsb_base_expr and msb_base_expr can vary at run time." L15784-15788: "A
  part-select that addresses a range of bits that are completely out of the
  address bounds of the vector, [...] or a part-select that is x or z shall
  yield the value x when read and shall have no effect on the data stored when
  written. Part-selects that are partially out of range shall, when read,
  return x for the bits that are out of range and shall, when written, only
  affect the bits that are in range."

- `part_widths.sv`: nets of 1, 32, 33, 64, 65, 128, 129 and 300 bits driven
  in parts of 1, 5, 33, 64, 65 and 129 bits (each no wider than its net):
  `+:` parts of child instances that tile the net, the last one leaving it at
  the top; constant parts `[P + K - 1 : P]` whose bounds are the child's
  parameters (instance bodies share them as record fields); `-:` parts of
  generate blocks from the top down; one child instance per bit. The sources
  take known values, x and z, known values again and all ones. A `-:` part
  that leaves the net at the bottom keeps that net's driver slots, so 87 of
  104 groups are plain. The parts outside the net follow 11.5.1 L15786-15788
  above.
- `part_ranges.sv`: nets declared `[0:69]`, `[100:4]`, `[-3:5]`, `[0:39]`,
  `[47:8]` and `[0:15]` driven by indexed parts both ways, bit selects and
  constant parts; a bit select and an indexed part whose constant index has
  x or z bits, which write no bit (the part by 11.5.1 L15786-15788 above;
  11.5.1 L15738-15740 states only that such a bit select reads x, and the
  industry-standard simulator writes no bit, as 7.4.6 L8235-8237 states for
  an array: "Writing to an array with an invalid index shall perform no
  operation."); constant parts that leave a net at either end, of 6 and 7
  bits and of 70 bits; two-state sources (a `bit` variable, and a child's
  `bit` output port) of a net; the cells of a net array driven in parts of 1
  to 35 bits. An indexed part that leaves an instance's net keeps the slots
  of that net (18 of 20 groups are plain). 6.7 L5186: "a net is composed
  entirely of 4-state bits"; 6.11.2 L5489-5490: "When a 4-state value is
  automatically converted to a 2-state value, any unknown or high-impedance
  bits shall be converted to zeros." 7.4.2 L8057: "Elements of net arrays
  can be used in the same fashion as a scalar or vector net."

The order in which a plain group changes is decision SB-D6
([lrm_decisions](../../../../docs/lrm_decisions.md),
`lrm_decisions/SB-D6_net_parts_update_with_their_drivers.sv`).
