# Single-driver nets

`sim_plain_nets` runs these fixtures in both optimizer modes. A `wire`, `tri`,
`uwire` or `logic` net whose only driver is one strong, undelayed continuous
assignment to the whole net is lowered as plain storage that the assignment
writes like a variable (`src/sim/codegen/lowering/collection/nets/plain_nets.rs`);
every other net keeps its resolved group. Each fixture pairs the guards that
keep a group with a net beside them that is lowered, and the test counts the
resolved groups of the generated model. Every expected output matches the
industry-standard behaviour.

6.6.1 L4768: "A wire net can be used for nets that are driven by a single gate
or continuous assignment." 10.3.2, 10.3 L12761-12762: "Continuous assignments
shall drive values onto nets or variables, both vector (packed) and scalar.
This assignment shall occur whenever the value of the right-hand side changes."

- `z_driver.sv`: a single driver of z, x, 0 and 1 (and a vector net declaration
  assignment with z bits) gives the net exactly its value; the input port that
  merges with the net (A21-D2) and the child's output show it too. No group.
- `forced.sv`: a forced net, and a net whose merged input port is forced, keep
  their groups; released, each takes its driver's value at once. 10.6.2
  L13397-13399: "A force procedural statement on a net shall override all
  drivers of the net ... When released, the net shall immediately be assigned
  the value determined by the drivers of the net." Two groups.
- `strength_reader.sv`: nets read with `%v` keep their groups and show their
  driver's strength (21.2.1.5); the net beside them is plain. Two groups.
- `other_drivers.sv`: a second driver anywhere keeps the group: a child's
  output port, a continuous assignment in another instance through a
  hierarchical name, a gate and a switch; values are the resolution of all
  drivers (Table 6-2).
- `constant_z.sv`: a constant driver with z bits starts those bits z and never
  changes them, so processes waiting on them never wake (decision T0-D4); a
  constant driver without z bits is plain. Two groups.
- `kinds.sv`: a continuous assignment delay, a net delay, a drive strength, a
  driver of some bits only (the others are z), a concatenation target, and the
  `tri0`, `tri1`, `supply0` and `wand` kinds keep their groups and show
  their effect; the `uwire` beside them is plain.
- `vpi_net.sv` and `vpi_net.c`: in a model that keeps the VPI catalog (`--vpi`,
  or a call of a user system task) a single-driver net stays a `vpiNet` with its
  driver and loads, and a value put on it holds until its driver changes.
  38.34 L64211-64215: "the value supplied overrides the resolved value of the
  net. This value shall remain in effect until one of the drivers of the net
  changes value."
