# Nets driven in parts

`sim_plain_groups` runs these fixtures in both optimizer modes. Every expected
output was checked against the industry-standard simulator available.

- `vpi_values.sv` and `vpi_values.c`: in a model that keeps the VPI catalog
  (`--vpi`, or a call of a user system task) a net driven in parts is a
  `vpiNet` with one driver per part. A value put on it holds until one of its
  drivers changes, which resolves every bit again, not only the changed
  driver's part. 38.34 L64212-64215: "the value supplied overrides the
  resolved value of the net. This value shall remain in effect until one of the
  drivers of the net changes value. When this occurs, the net shall be
  reevaluated using the normal resolution algorithms." Nothing prints after the
  put in the same call, so the lines do not depend on when the put's
  value-change callback runs.
