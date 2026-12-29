# Waveform fixtures

These file-backed designs cover the ordinary Verilog waveform tasks in IEEE
1364-2001 §18.1.1–18.1.6: `$dumpfile`, `$dumpvars`, `$dumpon`, `$dumpoff`,
`$dumpall`, `$dumplimit`, and `$dumpflush`.

- `controls.sv` checks dump activation, snapshots, flush, byte limits, X/Z,
  real values, and final-block writes.
- `depth.sv` checks finite hierarchy depth and descending/nonzero array bounds.
- `named.sv` checks named scalar and whole-array selection with declared elements.
- `unlimited.sv` checks unlimited hierarchy, escaped/colliding identifiers,
  array names, and packed/real storage declarations.
- `aliases.sv` checks that reference-port aliases retain every declared HDL
  identity while sharing one waveform value identifier.
- `true_net_alias.sv` checks that both names of a true net alias receive the
  resolved driver value in the VCD catalog.
- `wide.sv` dumps 4095-, 4096-, 4097- and 65536-bit vectors (zeros, ones, and
  `z`/`x` end bits) and checks every value-change record at full width.
- `wide_limit.sv` is built with `--define LIMIT=<bytes>` and checks that a
  `$dumplimit` boundary keeps or rejects a 65536-bit record as a whole.
- `fst.sv` is the FST counterpart for the generated-model reader probe. One
  built model also reruns concurrently in private `LLG_SIM_OUT_DIR`s, and with
  `LLG_SIM_WAVE_FILE` paths whose creation fails.
- `cli_wave.sv` has no waveform tasks; `llg --wave` dumps it as VCD or FST,
  with and without `--wave-depth`, and the same option overrides `depth.sv`'s
  own `$dumpfile`/`$dumpvars`.
- `members.sv`: combinational members (decision T1-D15) store slices of one
  vector from a generate loop, a chain through an instance and a reader of
  parts of both; `llg --wave` records each settled value, as a trusted
  simulator dumps them at the end of each step (x and z sources included).
- `many_registrations.sv` registers 1,048,576 memory cells and 4,096 port
  aliases of one clock; `llg --wave --wave-depth 1` must start and finish it
  within the run's time bound (model start stays linear in the number of
  registrations), print the display lines a trusted simulator prints, and dump
  the four top-level signals.
- `output_redirect.sv` writes a waveform, a `$fopen` file and `$writememh`
  output and reads `$readmemh` input, so one built model can be rerun with
  `LLG_SIM_OUT_DIR`, `LLG_SIM_WAVE_FILE` and `LLG_SIM_LOG_FILE`.

The owning Rust suite runs every fixture in optimized and `--no-opt` modes,
with `--wave-tasks` where the design's own tasks dump (dumping is off by
default, decision S47-D16; `S47-D16_dump_tasks_need_switch` in
`lrm_decisions` covers the default and each switch), and
uses independent VCD/FST metadata and value oracles; every VCD it reads must
also parse with the independent reader `tests/support/vcd.rs`. Values are
recorded at most once per time step with their end-of-step value, not at all
when it equals the last record (S47-D14), and `$dumpvars`
starts the dump at the end of its step (SIM-047, S47-D1/D2), so a `$dumpvars`
checkpoint holds the values assigned in the rest of that step. A `$dumplimit`
stop appends a `dump limit reached` comment (S47-D8). The SIM-047 acceptance
is in [`feature_completion/sim_047`](../feature_completion/sim_047/readme.md).
