# Simulation speed versus model compile time

`llg` emits a C11 model per design and builds it with the platform C compiler,
so a design pays twice: once to compile the model, then on every simulation
run. This page records each generated-code and runtime choice that can affect
simulation speed, even only in theory, whether it trades against compile time
or memory: the decision and the measurement behind it. Compile-only changes,
such as compiler warnings, build parallelism and identifier length, are left
out.

Rules applied to every decision:

- Simulation output stays byte-identical.
- A compile-time gain must not slow simulation beyond measurement noise.
- Size thresholds are named constants chosen by measuring several designs,
  never one test's shape.

Measurements: Linux x86-64, GCC 14, compile time from
[`perf/scripts/compile_time.py`](../perf/scripts/compile_time.py), simulation
time from [`perf/scripts/corpus.sh`](../perf/scripts/corpus.sh) in alternating
A/B pairs (medians), profile shares from the SIGPROF sampler in
[`perf/README.md`](../perf/README.md). Design names below are configurations of
those scripts. Differences within the observed spread are reported as noise.

## Adopted

### C optimization level: `-O3`

- **Trade-off:** lower levels compile faster; higher levels simulate faster.
- **Decision:** `-O3` by default. `--model-opt-level <O0|O1|O2|O3|Os>`
  selects another level.
- **Evidence:** the sum of the five standard corpus simulation medians is
  39.2 s at O1, 29.6 s at O2 and 28.4 s at O3; `wide-values` is 20% faster at
  O3 than at O2. Large models build equally fast at O2 and O3
  (`many-registers-10k` 48.5 s at both). Only small models build faster at lower
  levels (`tasks`: 4.0 s at O2 against 6.7 s at O3, single cold builds), where
  both are seconds.

### Shared code for repeated instances

- **Trade-off:** one body per class of identical instances shrinks the C and
  its compile time. Each storage access then goes through an instance record
  (one extra load), and shared subroutines take a hidden argument.
- **Decision:** share classes with at least `LLG_SHARE_MIN_INSTANCES`
  instances (default 4; `unlimited` disables), in
  [`model/sharing.rs`](../src/sim/emit_c/model/sharing.rs).
- **Evidence:** at 4 instances the model compiles 41% faster (19% at 2), with
  simulation within noise. On the corpus, `tasks` simulates 10.8% faster and
  `many-masked-20k` 9.9% faster; the rest are within noise. Pairs and triples
  stay unshared because their gain is small.
- **Netlists:** cell bodies with specify paths, sequential UDPs and bit-select
  port links share too: their path sets, UDP states and selected bits are
  record operands. At 4,000 cells the model builds and runs in 5.1 instead of
  21.4 s (buffer chain), 6.4 instead of 24.7 s (hierarchical blocks) and 7.2
  instead of 147 s (inverters on bus bits), with identical output. Simulation of
  2,000-cell netlists with 5,000 input toggles is not slower (10.7-11.5 to
  9.7 s with path delays, 54.6 to 50.4 s on bus bits, three runs each).

### Per-instance netlist data as tables

- **Trade-off:** per-instance data (nets, path and timing-check sets,
  coroutine descriptors, spawns) emitted as initializer code makes the C, its
  compile time and the executable grow by several KB per cell. As table rows
  plus per-module templates, the runtime lays the structures out once at
  start (one loop per kind) and a shared body class has one descriptor.
- **Decision:** nets are `llg_net_shape_t` rows plus exact-size pools laid out
  by `llg_net_layout`; path and timing-check sets are per-module templates
  plus instance references (`llg_module_paths_layout`,
  `llg_timing_checks_layout`), and their condition evaluators take the
  instance record as context; a shared root class has one descriptor, one
  record array and `llg_model_spawn_class` row ranges; identical frame-size
  assertions are emitted once. Generate-iteration bodies of every kind, driver
  slots, SDF gate delay slots and per-site inertial handles are sharing
  operands. The structures the scheduler reads are unchanged, so the
  simulation fast paths are too.
- **Evidence:** `model.c` per cell 6.4-7.5 KB -> 0.5-0.75 KB (chain, hier and
  bus netlists at 4k-256k cells, 9.5-12.7x); 64k-cell gcc build 572 -> 10.5 s
  (chain) and 1,325 -> 13.3 s (hier), executable 374 -> 59 MB and 421 -> 76 MB,
  simulation 17.8 -> 14.9 s and 615 -> 602 s with identical output. Interleaved
  4k-cell and corpus simulations are within 2% (wide values +1.2%, half of
  it from the runtime build alone). `many-registers-10k`/`20k` compile in
  0.55/0.91 s instead of 2.2/4.8 s, unlike the rejected model-wide descriptor
  array, because only bodies of one shared class share a descriptor.

### Timing tasks as calls, not inline expansions

- **Trade-off:** inlining saves a call and frame per invocation; calls avoid one
  copy of the task body per call site.
- **Decision:** event, disable and timed tasks are called. Tasks with `ref`
  event formals are specialized per static actual instead of inlined.
- **Evidence:** on `testbench_tasks` N=128, `model.c` shrinks from 20.2 to
  5.8 MB and its compile from 108 to 27 s. `tasks` simulation drops from 2.48
  to 1.60 s, because the smaller code fits caches better. (That A/B also
  includes compact identifiers, which do not affect run time.)

### Ports sharing their source

- **Trade-off:** a port is a continuous assignment, so a copy process per
  port keeps both sides independent objects, but every change of a clock or
  other widely connected signal wakes one copy process per instance before
  any reader. Sharing storage removes those processes; the sink then shows
  the source's new value in the same evaluation.
- **Decision:** a port sink shares its source's root storage when that is
  what a merge would give: an input variable formal of a whole variable of
  the identical type (decision A21-D1), an output variable actual that only
  the port writes (A21-D3), and a `wire`/`tri`/`logic` net sink that only
  its port drives, merged with a variable, plain net (below) or whole resolved net
  source of the same type (A21-D2). A net sink with other drivers or a dominating net type
  merges with its source into one resolved net instead (A21-D4), which costs
  one group and no process. Every other case where sharing would be
  observable keeps the copy (force/release on a variable sink, conversions,
  initializers, net delays, selected actuals, specify paths and timing
  checks, SDF, a variable source in a VPI model (A21-D6),
  `--vpi-port-delays`, a time-0 observer of a source
  that does not start at X, a variable sink a virtual-interface handle
  writes, found by one scan of the owned assignment targets before
  lowering), in
  [`collection/port_aliases.rs`](../src/sim/codegen/lowering/collection/port_aliases.rs),
  [`collection/nets/port_sinks.rs`](../src/sim/codegen/lowering/collection/nets/port_sinks.rs)
  and [`collection/nets/port_merges.rs`](../src/sim/codegen/lowering/collection/nets/port_merges.rs).
  An indexed part-select port actual whose index is a constant per generate
  iteration becomes a constant part-select whose bounds are record operands
  of the shared body.
- **Evidence:** on 64-instance port-select workloads the simulation is 38%
  (`lfsr[i % 28 +: 4]` actuals) and 43% (constant inputs) faster than with a
  copy per input (A21-D1). Net and output ports (A21-D2, A21-D3), pinned
  medians of 7 interleaved runs: a 256-stage `input wire`/`output wire`
  hierarchy (16-bit, depth 3) 14.5 s → 1.9 s (2304 links and 2304 of 2817
  net groups gone, `model.c` 494 → 167 KB); the same hierarchy with variable
  outputs 1.94 → 1.01 s (768 links gone, `model.c` 274 → 122 KB). The small
  designs lose all their links (cpu 21, fifo 15, uart 6) with times within
  noise; net-array element and part-select actuals keep theirs, and the
  corpus workloads, which have no instance ports, generate identical C. Merged net ports (A21-D4), pinned medians of 7 interleaved runs: 1,000
  generate instances, 20,000 cycles, each with a whole `wire` net into a
  child that also drives it 11.1 s → 8.5 s (−23%), and into a `tri0` formal
  7.7 s → 5.2 s (−32%); 1,000 links and 1,000 of 2,001 net groups gone,
  `model.c` 822 → 668 KB and 739 → 585 KB. The `perf/` corpus and designs
  generate identical C. Selected net actuals (A21-D5) merge bit by bit, plain ones too since
  merged formals became one-run net alias views (see "One-run net alias
  views" below). A net alias view refreshes only the
  changed net's parts (`llg_net_alias_ref`); rebuilding it from every part
  per bit change was quadratic (a 1,000-bit bus with coerced one-bit inputs,
  1,000 cycles: 24 s → 1.6 s). Pinned medians of 5 interleaved runs, 1,000
  instances, 20,000 cycles: inputs on whole `wire` net-array cells 13.0 s →
  10.3 s (−21%, 1,000 links gone, `model.c` 3.5 → 1.5 MB); coerced inputs on
  cells 19.8 → 18.9 s; coerced one-bit inputs of a bus driven per bit
  13.6 → 14.7 s (+8.5%) and of a bus with one wide driver 8.2 → 11.1 s
  (+37%), the cost of the merged nets the copies got wrong (since recovered
  by shared groups, below). Plain bus-bit
  inputs, outputs and gate netlists keep identical C (4.5 → 4.5 s), as do
  the `perf/` corpus and designs.

### Shared groups for split vectors

- **Trade-off:** when the bits of a vector net join different electrical
  roots (a selected port or inout per bit, a piecewise alias), one group per
  bit makes every wide driver of the vector write one slot per bit and every
  bit change refresh the vector's alias view; one shared group gives every
  per-bit member and driver a full-width slot of its own, so its slot memory
  and the cost of a write spanning it grow with members times width.
- **Decision:** `collection/net_partition.rs` keeps adjacent columns in one
  group while some member continues and every member and source covers one
  contiguous affine range, up to `MAX_SHARED_RUN_SLOT_BITS` (2^22 slot bits);
  a narrow source writes only its part of its slot (`IrLhs::Part`, shared
  bodies take the bounds as operands), a ranged publication refreshes only
  the alias parts it overlaps (`llg_net_alias_span`, from
  `LLG_NET_ALIAS_SPAN_MIN` = 16 entries), and a selected driver turning off
  keeps its interval node.
- **Evidence:** pinned medians of 5 interleaved runs, 1,000 instances,
  20,000 cycles (load average 3.5 → 2.9): coerced one-bit inputs on a bus with
  one wide driver 11.1 s (per-bit groups) → 7.95 s, below the 8.18 s of the
  old copies; driven per bit 15.0 s → 12.3 s (copies 13.5 s); `model.c`
  1.11 → 1.01 MB and 1.17 → 1.12 MB (copies 0.69 and 0.79 MB). Merging every
  plain selected port (a probe, 3 runs): a 1,000-bit bus of one-bit inputs
  4.49 s (copies) → 2.69 s, `model.c` 0.42 → 0.77 MB; a 256×8 nand netlist
  14.3 s → 9.2 s, `model.c` 0.93 → 2.89 MB. The `perf/` corpus and designs,
  gate netlists and plain selected ports generate identical C.

### One-run net alias views

- **Trade-off:** a merged formal is a declared view of resolved group bits.
  A view with its own storage, part array, descriptor, storage-table entries
  and start step cost about 440 B of C per formal against about 110 B for a
  copy's net and link, so merging every plain selected port, although faster,
  made `model.c` 1.8–3× larger. A view without storage costs a little
  runtime work at start (one loop) and is limited to views whose whole width
  is one run of one group slot.
- **Decision:** such a view (`IrSignal::net_view_part`) is a zeroed
  `llg_net_alias_t` plus one `llg_net_view_t` row of the model-wide
  `llg_net_views` table; `llg_net_views_start` binds it and starts it from its
  group, so it has no storage and no start step. Other views keep the old
  form. Plain selected ports now merge (A21-D5). Member slots of a bit-level
  group whose views are all one-run views of it are silent
  (`silent_slots`): a group with one source then resolves at once, as the
  source's own net did, instead of deferring like a multi-driver net (S2-D11),
  so a time-0 reader of a constant-driven vector still sees its value.
- **Evidence:** pinned medians of 5 interleaved runs, 20,000 cycles (load
  average 6.6 → 8.4; before = the old exact copies; `model.c` sizes and
  Release `-j1` compile times): a 1,000-bit bus of one-bit inputs 4.51 s →
  2.57 s, `model.c` 421 → 404 KB, compile 48.6 → 47.0 s, peak RSS 6.1 → 5.1 MB;
  a 256×8 nand netlist 21.0 s → 9.65 s, `model.c` 926 → 759 KB (merged with
  the old views: 2.89 MB), compile 43.8 → 43.9 s, peak RSS 15.6 → 9.0 MB.
  Designs that already merged get smaller with the same run time: coerced
  one-bit inputs on a bus driven per bit 12.6 → 12.5 s, `model.c` 1.12 →
  0.75 MB, compile 61.7 → 50.3 s; with one wide driver 8.05 → 8.03 s (7 runs),
  1.01 → 0.65 MB, compile 54.9 → 45.7 s. `perf/designs/gen16_proto.sv` and
  `gen64_proto.sv` now merge their selected ports (96.5 → 86.0 KB and 154 →
  144 KB); the rest of the `perf/` corpus and designs, the gate fixtures and
  `instance_sharing/netlist_cells.sv` generate identical C, and the
  bit-level net fixtures all shrink (for example `net_partition/ranges.sv`
  700 → 582 KB).

### Per-bit delayed drivers of shared groups

- **Trade-off:** merging selected ports (A21-D5) puts a vector's per-bit
  drivers into one shared group. The copies it replaced kept a group per bit
  and coalesced the vector in their links, which run inside the region drain
  (S2-D11); a merged group lost that point. Its delayed drivers maturing
  together then published the group, refreshed its wide views and checked
  every selected reader of the vector once per bit, a narrow delayed record
  carried a group-wide value and mask, and each driver started from a
  group-wide constant, so time and `model.c` grew with drivers times width
  (`mixed_perf`, 500 stages: 0.69 s with copies, 2.8–4.2 s merged; gprof:
  55 M reader part selects against 2.7 M).
- **Decision:** the inertial updates due at one time commit as one batch
  (`commit_inertial_batch`): a net publishes once per batch, with every
  driver update due then, and only the order of same-time update events
  changes (IEEE 1800-2009 4.7). Until decision SB-D4 a write over a bit the
  batch had already written first published everything pending, so two
  drivers released together showed an intermediate value. A delayed driver of a constant part of a net slot
  keeps only those bits (`llg_inertial_part_net`) and starts on them
  (`llg_net_write_driven_part`), and a gate with one contribution selects it
  from its value without a per-evaluation local. No cost model is needed:
  the merge is no slower than the copy on the measured designs.
- **Evidence:** pinned medians of 5 interleaved runs (load average 5–16;
  copy = before plain selected ports merged, base = before this change):
  `mixed_perf` 0.693 s (copy) / 2.99 s (base) → 0.688 s, `model.c` 1.15 /
  2.98 → 1.09 MB; with `--vpi` 1.35 / 3.67 → 1.43 s (all ports kept with
  `--vpi-port-delays`: 1.73 s base, 1.34 s new); a 1,000-cell scattered
  design (UDP flip-flops, tri-state drivers on a `tri0` vector, three
  vectors) 3.08 / 4.73 → 1.95 s, `model.c` 7.85 / 14.0 → 2.54 MB, and with
  `--vpi` 1.97 / 3.92 → 1.66 s. The earlier merge wins stay (3 runs): a
  1,000-bit bus of one-bit inputs 4.50 / 2.54 → 2.58 s, a 256×8 nand netlist
  16.95 / 9.11 → 8.35 s; `udp_perf` (7 runs) 2.57 / 2.56 → 2.55 s and the
  port hierarchies are within noise. Outputs are identical. The `perf/` corpus and
  designs, the gate fixtures and the port hierarchies generate identical C;
  `udp_perf` (per-bit delayed UDP outputs on one vector) shrinks 3.34 →
  0.88 MB.

### Loops and tables instead of unrolled statements

Each item replaces per-element C with a table and a loop, sometimes calling a
non-inlined helper. The trade-off is loop control and indirection per element
against code whose size, and compile time, grows with the element count.

| Construct | Decision | Compile | Simulation |
| --- | --- | --- | --- |
| Net storage setup and teardown | One cell array per net; descriptor tables | `many-registers-10k` build 86 → 4 s | Startup only; corpus within noise |
| Combinational UDP | One truth table per primitive, evaluated by `sv4_udp_eval` | UDP model GCC 32 → 0.2 s; 1.7 MB → 50 kB of C | 15% faster |
| Combinational UDP lookup | Dense `3^n` output index per definition up to 10 inputs; inputs read in place | 4,096-instance mux array: 15.8 → 9.8 MB of C | 2,000 input steps: legacy about 24 → 13 s, compact 9.2 → 5.5 s (shared host) |
| Repeated identical concatenation operands | Loop from `REPEAT_VALUE_MIN_COUNT` (4) repeats | deep-defaults GCC 43 → 4 s | 2.7 → 1.9 ms |
| Whole unpacked-array values (copy, compare, `?:` merge, formals, NBA, continuous assignment, `%p`) | One runtime call per run of at least `LLG_DENSE_CELL_RUN_MIN` (6) consecutive cells, in dense or descriptor storage | 256 elements: up to 1.24 MB → 24 kB of C, GCC up to 83 → 0.2 s and 2.3 GB → 41 MB; 4,096 elements: 10-19 MB → 14-22 kB, and the per-element model did not finish compiling at `-O3` in 3 hours; 5,000-element task and `%p` fixture 17.3 MB → 41 kB | 144 pairs at 16 and 256 elements: median 0.26× (0.03-0.26× for whole-value operations at 256); 4,096-record copy at `-O1`: 7.27 → 0.93 s |
| Wide periodic constants (whole-array defaults) | One period, replicated at startup, from `PERIODIC_CONSTANT_MIN_BITS` (4,096) bits and 4 repeats | 4,096-record formal default: 60 kB → under 1 kB of C | Startup only |

The repeated-operand threshold is 4 because shorter runs gained at most a
few percent of compile time. Below the threshold, emission is unchanged.

The cell-run threshold is 6 cells, from 90 pairs of per-element code against
range calls (8-bit cells, 36-bit records and nested records; copy, `?:`
merge, `==`, task formals and default initialization; 4 to 16 elements).
From 6 cells every pair was faster (at most 0.72×, median 0.56×; 0.38× at
16). At 4 and 5 cells the medians were 0.65× and 0.62×, but copying 4
records and initializing 5 nested records measured 1.16× and 1.19× in single
pairs, so shorter runs keep per-element code, which stays bounded by the
threshold. The range calls gather a run into limb words and build the value
once: inserting cell by cell renormalized the whole wide value per cell,
which made a 4,096-record copy quadratic (1.7× slower than per-element
code at `-O1` instead of 0.13×).

### Long bodies as helper functions

- **Trade-off:** GCC and Clang optimize a function in time superlinear in its
  size, so one C function per long body compiles slowly; a helper function per
  statement run adds one call and an exit test per run.
- **Decision:** statement runs that share no state with the rest of the body
  are moved into static helpers of at most `LLG_OUTLINE_RUN_WEIGHT` (1,024)
  weight units: IR nodes, plus two per formatting argument and two per block
  scope for the fixed C they render, so a unit is one to two C lines in
  every statement form and helpers stay at about 700-1,800 lines; runs under `LLG_OUTLINE_MIN_RUN_WEIGHT` (128) stay inline, so
  bodies up to one run keep their C byte for byte
  ([emitter notes](../src/sim/emit_c/evaluation.md),
  [residual cases](known_issues.md#long-bodies-that-cannot-be-outlined-compile-superlinearly)).
- **Evidence:** `--no-opt` `rtl_006` constant-operand bodies repeated 1, 2, 4
  and 8 times in one `initial` block (9,000 to 70,000 lines of C), one CPU:
  GCC 5.7, 13.5, 38.6 and 129.6 s become 2.1, 3.9, 8.1 and 14.1 s; Clang 19
  3.0, 10.2, 43.2 and 196.6 s become 1.7, 3.4, 7.7 and 16.9 s. Weights 256
  to 4,096 were measured on the same series and on 3,000 distinct
  assignments: 4,096 was slower throughout and 2,048 below 8 repeats, and 256
  and 512 were no faster on distinct statements (Clang 2.7 s against 1.6 s)
  while growing the C by 3-9%. Their gain at 4 and 8 repeats came from GCC
  folding identical helpers of the repeated text, which real bodies rarely
  contain. Across 2,665 test fixtures per optimizer mode, 44 (default) and
  52 (`--no-opt`) models change, 6% smaller (block locals move from the
  coroutine frame into helper C locals), and the rest are byte-identical, as
  are the `perf/` corpus and `perf-portsel` models. Hot loops that do split (400
  assignments per cycle in 3 helpers; a 16-arm `case` of 60 assignments per
  arm in 16 helpers) ran 1.006× and 1.008× the inline time, within the
  spread of 7 interleaved pinned pairs.
- **Evidence (weight units):** counting IR nodes alone, a `$display` of 17
  folded constants weighed 19 and rendered about 90 lines, so the optimized
  `rtl_006` constant rows became a 4,610-line helper, which MSVC `/O2` did
  not compile within 180 s on Windows CI (a 2,900-line helper did). With
  the per-argument and per-scope units, and constant arguments built in
  their argument entry, the largest helper is 1,284 lines (largest of any
  test fixture model: 1,777 lines; before, 68 fixture models in the two
  modes had a helper over 2,000 lines), and GCC 14 `-O2` (the local stand-in for MSVC) builds the model
  in 0.6-0.9 s instead of 1.4 s. Run weights 768 to 2,048 were measured
  again on those rows, the 1x-8x series, 3,000 distinct assignments and a
  mixed-type fixture (GCC 14 and Clang 19, `-O2`/`-O3`, one pinned CPU, host
  load about 20): no setting was best on every input, 768 was faster with
  GCC on several inputs but 2.3× slower with Clang on the distinct
  assignments (`--no-opt`), as 512 was before, so 1,024 stays. Generated
  C changes only in long bodies and in formatting calls with constant
  arguments; `perf/` hot loops keep their C.

### One solver feed per randomize problem

- **Trade-off:** a class `randomize()` feeds, solves and commits its problem
  in a few thousand lines of C. Inline at every call site, that code is
  repeated per site and per instance and makes the calling function huge.
  A shared function adds a call per `randomize()`, and the generic function
  boundary (its own temporary scope, a return cell, copied formals) costs
  about 250 ns.
- **Decision:** every class `randomize()` call calls a feed function. A call
  without inline constraints calls the feed of its dynamic class and
  variable selection: one generated method per problem, with a per-site
  record of session, name and site string
  ([lowering](../src/sim/codegen/services.md#constrained-randomization)).
  A call with inline constraints calls a feed of its own per dynamic class
  case, lowered in the caller's scope, which borrows the caller storage its
  block names: one address parameter per variable, read in place, because
  the feed never suspends. The feed's C ABI costs no more than the inline
  feed: the site is a `uint32_t`, the
  status is written through the caller's address, the call site has already
  checked the receiver, the feed works on a run of its caller's
  temporaries instead of a scope of its own, and a call takes the one scope
  mark the inline feed took: the feed marks no frame without frame cells and
  a single-class call site opens no block
  ([emitter](../src/sim/emit_c/owned/readme.md)). The site argument is an
  instance operand, so instance bodies that randomize share. Only
  `std::randomize` and free checker variables are fed in place: the variables
  they randomize are the caller's own storage.
- **Evidence:** across the fixtures, 108 randomizing models per optimizer
  mode change, 11.4 % smaller; their largest function goes from 42,829 to
  7,627 lines at most and their `-O3` compile time from 413.7 to 303.3 s
  (one pass; the slowest goes from 86.4 to 72.2 s, `wide_hierarchy_randomize`
  from 49.3 to 13.9 s). The rest are byte-identical, as are the `perf/`
  models. Simulation output is identical. Run time, alternating pairs on one
  CPU: `randc_wide` +0.3 % and -0.3 % (11 pairs twice), 262,144 cheap `randc`
  calls -0.8 % (6 of 11 pairs faster); `solve_before_size` -1.5 %,
  `dist_weights` 0.0 %, `S30-D1` -1.5 % (3 pairs each). With the generic
  boundary the same calls ran 52 % slower and `randc_wide` 20 %; with a frame
  mark and a call-site block (two scope mark/end pairs per call, counted with
  gprof) both ran 3 % slower (0 of 11 pairs faster). Feeding the
  inline-constraint sites through feeds as well changes the same 104
  randomizing models in default, `--no-opt` and `--vpi`: +0.25 % C lines (a
  feed frame per inline site and class case; the other models change only in
  feed parameter names), the largest function shrinks in 57 and grows in none
  (`linked_function_receivers_inline` 6,158 to 2,973 lines), and their total
  `-O3` compile time stays 322 s (one pass; `inline_kinds` 25.2 to 13.3 s).
  Under clang ASan+UBSan the four-site `linked_function_receivers` model
  compiles in 22 s against 39 s with its inline site fed in place. Output is
  identical. Run time, 21 alternating pairs twice on one CPU: 200,000 `with`
  calls in a process -0.1 % and +0.2 %, in a function reading a `ref` formal
  and a queue +0.5 % and -0.3 %.
  An inline-constraint feed names no instance in its origin, and its site
  and temporary count are instance operands, so the instance copies of one
  body share its feeds and the bodies that call them: a module calling one
  inline randomize, instantiated 1, 5 and 50 times, takes 1,397, 1,770 and
  5,111 model lines instead of 1,397, 2,883 and 19,094 (the per-instance
  problem tables remain, about 76 lines a copy).

### Record storage by size

- **Trade-off:** a record keeps one leaf per member cell, each with direct
  access, below `LLG_RECORD_COLUMN_MIN_CELLS` (16) cells; at that size and
  above a member array is one descriptor column (`IrArray::descriptor`), as
  `collection/record_columns/choice.rs` decides from the type alone. A column
  replaces the branch per cell (or the whole-record flatten) with one lookup.
  Untouched pages of cells cost one table entry, and the site stays about 261
  lines at any size. Elements without a packed form
  follow the same rule: `real` cells are a column of doubles, and `string`,
  handle and record elements are one container. A queue, dynamic or
  associative element of a record of the column form keeps one leaf per
  member cell while all its leaves fit `NATIVE_VALUE_MAX_LEAVES` (4,096);
  past that, and for a member array above 4,096 cells, each member array of
  16 or more cells is one item, dense or stored on use
  ([known issue](known_issues.md#unpacked-records-with-dense-member-arrays-emit-per-cell-code)).
- **Why a fixed rule:** nothing else selects the form. A use the column form
  cannot lower is an error at its source location, never a second lowering in
  the other form, so a design's speed does not depend on what else it does.
  Columns show the VPI objects, toggle entities and dump names of the leaf
  form, with the same values.
- **What made columns no slower than leaves:**
  - A cell of an array of up to 4,096 cells is two loads away, a page and a
    position, instead of a hash probe.
  - The contents marker that lets `@(r)` and `$changed` see a cell write used
    to be republished through the full signal path on every cell change. It
    was the main cost of a write (0.169 → 0.110 s per 1M at 64 cells) and of a
    whole copy (3.38 → 1.03 s). Only an array that something reads as a
    whole keeps the marker (`IrArray::contents_marker`, see "Array cells
    without change markers"; a scan of the rendered `model.c` decided this
    before), and a run with no marked array skips the lookup.
  - A write to an array something does read still flips the marker, but a
    flip no longer allocates: `sv4_t` owns heap storage, and `sig_write` built
    three owners to change one bit. An established marker flips in place and
    publishes two constant values (0.168 → 0.122 s per 1M at 64 to 1,024
    cells), the same publication and order as before.
  - Copies and comparisons read whole arrays in place instead of through a
    scratch image built one allocated cell at a time, and a blocking copy
    between arrays of one type writes only the cells that differ.
- **Result:** `r.a[k] = 7; y = r.a[k];` at 4,095 cells, one site: 179,889 lines
  and a build over 300 s become 261 lines and 0.3 s, with a `string` member;
  33,571 lines and 15.8 s become 260 lines and 0.3 s with a packed one.
  Medians of 5 interleaved rounds pinned to one core, seconds for 1M
  operations, per cell to column:

  | Operation | `string` member, 16 | 256 | 4,095 | Packed record, 16 | 256 | 4,095 |
  | --- | --- | --- | --- | --- | --- | --- |
  | Read, constant index | 0.114 → 0.112 | 0.116 → 0.111 | 0.116 → 0.112 | 0.679 → 0.111 | 51.0 → 0.112 | 12,100 → 0.112 |
  | Write, constant index | 0.120 → 0.103 | 0.123 → 0.101 | 0.124 → 0.102 | 2.77 → 0.103 | 39.3 → 0.103 | 2,110 → 0.102 |
  | Read-modify-write, constant | 0.178 → 0.154 | 0.181 → 0.156 | 0.184 → 0.157 | 3.29 → 0.155 | 47.8 → 0.156 | 2,230 → 0.155 |
  | Scalar member read-modify-write | 0.121 → 0.121 | 0.123 → 0.124 | 0.123 → 0.123 | 3.38 → 0.124 | 47.6 → 0.122 | 2,250 → 0.123 |
  | Read, run-time index | 0.239 → 0.218 | 0.238 → 0.188 | not built → 0.186 | 0.823 → 0.216 | 50.6 → 0.187 | not built → 0.183 |
  | Write, run-time index | 0.262 → 0.204 | 0.257 → 0.174 | not built → 0.171 | 2.93 → 0.204 | 39.1 → 0.173 | not built → 0.172 |
  | Whole copy | 0.629 → 0.149 | 8.65 → 0.752 | 173 → 10.7 | 1.36 → 0.117 | 63.4 → 0.723 | 12,400 → 10.8 |
  | Whole copy, all cells written | 2.09 → 1.23 | 31.4 → 16.2 | 605 → 265 | 3.53 → 1.18 | 143 → 16.0 | 23,800 → 259 |
  | Whole compare | 0.478 → 0.259 | 4.53 → 1.03 | no build → 13.6 | 0.343 → 0.147 | 4.69 → 0.917 | 1,560 → 13.5 |

  Per-cell packed records above 16 cells ran fewer iterations (4,096 at
  4,095 cells) and those rows two rounds; the rates are scaled to 1M. Whole
  compare at 4,095 `string` cells has no per-cell figure: the C compiler was
  killed building its 266,360 lines, twice. On a quiet host the spread between
  rounds was 3% at the median, with single rounds up to 60% off. The two
  column figures above per cell, the scalar member at 256 and 4,095 `string`
  cells, are 0.4% and 0.5% off, inside it.

  Memory per cell, in heap peak and static data over a one-cell record, per
  cell → column. "Written" fills the array and "one write" touches one cell of
  it; a leaf nothing reads has no storage, hence the zeros.

  | Member | 16 | 256 | 4,095 |
  | --- | --- | --- | --- |
  | `int`, packed record, written | 147 → 25.6 | 347 → 24.7 | no build → 24.9 |
  | `int`, packed record, one write | 147 → 25.6 | 317 → 6.1 | 332 → 0.5 |
  | `int` beside a `string`, written | 42.7 → 37.3 | 40.2 → 25.4 | no build → 24.9 |
  | `int` beside a `string`, one write | 0 → 37.3 | 0 → 6.8 | 0 → 0.5 |
  | `real`, written | 8.5 → 10.7 | 16.1 → 8.2 | no build → 8.0 |
  | `string` of 12 characters, written | 96 → 80 | 96 → 72.5 | no build → 72 |
  | `string`, empty | 64 → 48 | 64 → 40.5 | no build → 40 |
  | handle | 32 → 50 | 32 → 40.6 | no build → 40 |
  | record of `string` and `int`, written | 136 → 184 | 136 → 169 | no build → 168 |

  A column of packed cells is 24 bytes per written cell (`sv4_t`) plus a page's
  share of 48 bytes of header and an 8-byte table entry. Pages are 64 cells, so
  a sparse write costs at most 1,584 bytes and 0.125 per declared cell, and the
  worst spread (one write per page) reaches the cost of writing every cell.
  Above 32,768 cells the table entries sit in 4 KiB directories, allocated as
  their first pages are, beside a top table of one byte per 4,096 declared
  cells: a write to an untouched span of 32,768 cells costs a directory more,
  and a 2^24-cell array with ten scattered writes about 60 KB in all. A column
  of `real` is the doubles alone unless something observes it. Above 2^27
  cells a hashed cell costs 58 bytes. Container cells are 40 bytes (`llg_value_t`), which holds a whole
  `string` and its change links per cell.

  Container members hold their cells in the dynamic-array runtime. A constant
  index is one bound check in the model, and a record element written from a
  record of its type stores leaf by leaf and publishes once, so that write goes
  from 0.21 to 0.068 s per 1M. Run-time indices and whole copies gain most
  (`string` read at 16 cells 0.46 → 0.25, whole copy at 256 cells 11.7 → 1.50,
  record elements 18.4 → 4.19). `real` cells copy at 0.258 from 0.582 at 256.

  Eight rows of `string` and handle cells stay 0.9-3.5% above 16-cell leaves,
  under 5 ns: `string` read 0.144 → 0.148, write 0.104 → 0.107, handle copy
  0.103 → 0.105. Their model code differs by the bound check, and most of the
  rest is the runtime, not the access: 15-cell leaves, whose `model.c` is
  identical on both runtimes, moved the same way (`string` read 0.143 → 0.148,
  handle copy 0.103 → 0.104). Function placement alone moves these rows by
  about 4%: unswitching the whole-array cell loops took the 16-cell packed copy
  3% down and its compare 4% up with no change to their work, so that form was
  dropped.
- **Threshold:** 16 cells. Columns already win on accesses at 4 cells, but
  below 16 the tree stays a few hundred lines, so small records keep their
  form.
- **Selections of leaf records:** a record of integral members below the
  threshold is one signal per leaf, but its selections used to start from all
  leaves joined into one value. `r.a[1] = v` built a composite reference (six
  scoped descriptors) and merged the whole record through the wide
  part-select path, a read concatenated every leaf, and a run-time `r.a[k]`
  did both with a run-time selection plan. A constant selection inside one
  leaf now reads and writes that leaf (the whole leaf, or a constant part of
  it). A run-time element of a module record compares the index with each
  declared index, as for records with a `string` member; records of
  subroutines and procedural blocks keep the joined form for run-time
  elements. Instructions (callgrind, 1M accesses to a three-cell `int` member
  of a record of integral members): constant write 16.6G → 1.20G, constant
  read 3.28G → 1.17G, run-time read-modify-write 17.8G → 3.15G, which equals
  the same record with a `string` member. Wall clock (100 alternating pairs, both orders): constant write 92% faster, constant read 66%, run-time read-modify-write 83%.

### Coroutine frame: C locals wherever possible

- **Trade-off:** keeping every local in the coroutine frame is simplest and
  survives any suspension. But every access goes through memory, and the large
  frames slow GCC. C locals are faster to compile and run, but cannot live
  across a suspension.
- **Decision:** a declaration is a frame field only if its scope contains a
  resume point. Resume-stable frame fields that are read often are cached in C
  locals and reloaded after each suspension.
- **Evidence:** on a process without resume points but with 10,747 frame
  accesses, keeping everything in the frame doubled `model.c` and raised compile
  from 7 s to 15–19 s; scope narrowing removed both costs. Caching cut the
  `testbench_tasks` N=128 compile by 17%. Simulation was not timed separately;
  both changes only remove memory accesses, and output was identical.

### Cancellation checks only where cancellation can change

- **Trade-off:** a check after every statement is simple and conservative;
  each check costs code and time.
- **Decision:** check only after resume points and after operations that may
  disable the activation.
- **Evidence:** `testbench_tasks` N=128 checks fall from 44,631 to 8,222, and
  the compile from removing them drops 20%. Semantic oracles cover cancellation
  at call sites and scope exits.

### Wait inputs as compound literals

- **Trade-off:** event-spec arrays passed to a wait can live in the coroutine
  frame, filled by a copy before each wait, or be built in place as a C
  compound literal at the wait site. Literals drop the frame copy and shrink
  frames, but are rebuilt at every wait.
- **Decision:** compound literals. The runtime copies wait inputs during the
  call and keeps no pointer to them, so the literal may end with the call.
- **Evidence:** compile 2–6% faster, frames 4% smaller, and frame copies on
  `testbench_tasks` N=128 fall from 9,217 to 0. Simulation was not timed
  separately; output was identical.

### Indexed scheduler bookkeeping

Linear scans in the scheduler dominated simulation time. Indexes and intrusive
links make each operation independent of the total number of waiters,
processes or clock edges, at the cost of a few bytes per object.

| Structure | Decision | Simulation | Memory |
| --- | --- | --- | --- |
| Signal-change publication | Per-dependency waiter index instead of scanning every waiter; reverse-registration wake order kept | `zero-delay` 20× faster (31× at 20k), `many-registers-10k` and `many-masked-20k` 4.2×; one publish costs ~100 ns at 10k and 20k waiters (was 26 and 57 µs) | Process record 376 → 400 B, wait +24 B, activation +16 B, handle +8 B, 32 B per subscription; peak RSS about +1% |
| Waiter, process-handle and activation removal; process registration | Intrusive back-links and a free-slot bitmap: O(1) instead of list searches | Included above (these were 22–48% of samples) | Included above |
| Clock-history lookup | Exact-pointer hash index; entries expire at descriptor release and time-slot advance | `tasks` 75% faster, suite fixture 34%; lookup share 69% → 0.03% | 8 B per hash bucket (about 11–21 B per live entry); history holds only current-slot entries |
| Fork groups and named-event waiters | Tail pointers and back-links: O(1) fork-group append/unlink and event-waiter removal | One parent spawning 300k `join_none` children: 2,321 → 0.41 s; 1M children 1.34 s (previously over an hour); corpus within noise | Process record 400 → 424 B, fork group 72 → 88 B, 4 B per entry of a multi-event wait list; ~786 B per process at 1M |
| Value-scope address index, looked up for every write, NBA and pin target (global targets always miss) | Live entries and tombstones together within half the index (`LLG_VALUE_SCOPE_INDEX_LOAD_DIVISOR`). Only an insertion into an empty slot counts against it: a scope reopened at its address takes its own tombstone, so a process that opens and closes the same scopes every step never fills the index. Tombstones are dropped in place, without a second table, once they fill 1/8 of it, otherwise the index grows (`LLG_VALUE_SCOPE_INDEX_RECLAIM_DIVISOR`). A lookup outside the lowest and highest indexed address, which is every model global on the usual memory layouts, is answered without a probe, so its cost no longer depends on what the index holds. Home slot from one multiply (top bits of a Fibonacci product) instead of a 64-bit mixer. Backward-shift deletion was measured and dropped: its branch on each later entry of a cluster mispredicted, and the task corpus row ran 4% slower with 1.3% fewer instructions | Mean slots per lookup: 1,000 flops with NBAs 29.0 → 1.37, `k2_drive` 2.87 → 1.17, glitch row 4.71 → 2.18, `m_cells` 2.12 → 1.15; the clocking row 1.90 → 5.0, yet it runs 1.5% fewer instructions. Wall clock: the NBA rows 6–7% faster, `tasks` about 5%, the glitch rows about 5%, most others 1–3%; no row runs more instructions. One record-read row reads 1.3% slower with 4% fewer instructions and far fewer branch mispredictions (code placement). The address bounds, the exact load accounting and the in-place reclaim, instruction counts only (seven stack and data placements each, no row above its base in any): 1,000 flops with NBAs through locals −2.0%, `tasks` −3.4%, `wide-values` −1.1%, `many-registers` −0.9%, a five-NBA clocked process −1.1%, start-up-sized designs −0.1 to −0.6%; a clocked process whose scopes left the 16-slot index one entry short rebuilt it every cycle (3.4% of a small design's instructions) and no longer does. | 32–85 B per live entry (was 21–43); the first index has 32 slots (512 B) |

### Inline storage for common waits

- **Trade-off:** storing every wait's sensitivity list and value snapshot on
  the heap keeps one simple representation, but costs several allocations per
  wait. Inline storage avoids them, but every process record pays for the
  inline space, and the runtime carries two wait representations.
- **Decision:** one signal of up to 64 bits (`LLG_WAIT_INLINE_SPECS` = 1,
  `LLG_WAIT_INLINE_LIMBS` = 1) or one named event is stored inside the wait
  record. Wider, mixed and expression waits stay on the heap. Timed-queue links
  moved into the wait's payload union to make room, so neither the wait
  (128 B) nor the process record (400 B) grows.
- **Evidence:** a one-signal edge wait went from 5 allocations to 0, and a
  named-event wait from 1 to 0. Simulation: `many-registers-10k` 42% faster,
  `many-masked-20k` 28%, `zero-delay` 27%, the suite fixture 4%; `tasks` and
  `wide-values` within noise. Peak RSS fell slightly (`many-registers-10k`
  65.5 → 63.6 MB). Every measured clocked wait fit the inline capacity, so
  larger capacity would only add bytes per process.

### Frame-resident value cells

- **Trade-off:** a heap-allocated value scope per local per activation keeps
  every cell's lifetime independent of its frame. Putting the cell in the
  coroutine frame avoids the allocation, but enlarges the frame, and is only
  safe if nothing can hold the cell after the frame is reused.
- **Decision:** packed, real and string locals proven not to escape get their
  ownership node and cell in the frame. Anything that may outlive the frame
  keeps the heap path: NBA targets, `ref`/`output`/`inout` actuals, fork
  captures, waits on the local, clocking, VPI/DPI, monitor/strobe readers and
  any operation the analysis cannot prove safe. Process ABI 2 → 3.
- **Evidence:** `tasks` scope-storage allocations fell 9.4%. On a pinned A/B,
  `zero-delay` ran 7.5% faster and `tasks` and `many-masked-20k` 2.2% faster;
  the rest were within noise. Each eligible local adds 112 B to its frame (a
  task root frame grows from 1,640 to 2,760 B). Designs without eligible
  locals are unchanged.
- **Later:** a cell that owns nothing keeps no node
  ([value scopes only where an owner registers](#value-scopes-only-where-an-owner-registers)).

### Value changes settled at checks

- **Trade-off:** T1-D11 ([LRM decisions](lrm_decisions.md)) makes waiters see
  a change at a check, comparing the first and the last value. Publishing at
  each write needs no bookkeeping but pays for every intermediate value;
  settling at a check pays a record per changed storage per process turn or
  NBA batch, and a second look at the storage's consumers.
- **Decision:** a storage gets a record only when something observes it at
  its first write in the turn: a waiter on its row, a deferred trigger, a
  waited bound marker or array contents marker, or clocking history. Records
  and freed wait-source rows are pooled; a value of up to 64 bits is copied
  as a plain store on the compact backends. A storage without a row gets a
  rowless record, found through its clocking history entry or through a
  marker record it opened, so no row is created and freed per write. Bound
  markers are routed in one pass, a marker that toggles at once reuses the
  lookup that found it unwaited, a routed storage fires its marker records
  directly, and clock consumers are called only when they have entries, which
  also removes by-value `sv4_t` copies from every publication. On the compact
  backend a write of at most 64 bits keeps plain copies of its values instead
  of a registered snapshot scope: this speeds every narrow write, with or
  without a record. Per-write consumers (waveforms, timing checks, monitors,
  coverage) are unchanged; `disable iff`, force expressions, switch controls
  and VPI value-change callbacks moved to the check later (next section).
  Generated C changes only
  where a class handle store passes the previous handle
  (`llg_handle_changed`), and an event-clock sampled process calls
  `llg_wait_gate_at_write` before it arms.
- **Evidence:** 7 interleaved rounds pinned to one CPU, CPU seconds (user +
  system) of the model process, medians, O3 models, compact GMP backend,
  load 3–6 from other agents. A second copy of the base executables measures
  the noise: base copy against base is 0.975–1.025 by median for runs of
  80 ms or more. Output identical except where T1-D11 removes wakes.

  | Workload | Base s | T1-D11 s | Ratio | Base copy |
  | --- | ---: | ---: | ---: | ---: |
  | many-masked-20k | 0.283 | 0.285 | 1.009 | 1.002 |
  | many-registers-10k | 0.096 | 0.095 | 0.998 | 0.979 |
  | tasks | 0.080 | 0.076 | 0.957 | 1.002 |
  | wide-values | 0.329 | 0.325 | 0.986 | 1.003 |
  | zero-delay | 0.132 | 0.134 | 1.013 | 1.001 |
  | 2,000 waiters on one clock | 1.551 | 1.524 | 0.983 | 1.001 |
  | Every write changes a waited variable once per turn | 0.315 | 0.280 | 0.889 | 1.011 |
  | Clocking block present, 500 unwaited array cells written per cycle | 0.593 | 0.605 | 1.020 | 1.025 |
  | 256 array cells, each read by an `always @*` | 0.238 | 0.216 | 0.906 | 0.975 |
  | Default-then-override in 1,000 processes | 3.772 | 2.509 | 0.665 | 0.995 |
  | One vector, a waiter per bit | 1.486 | 0.062 | 0.041 | 0.996 |
  | Two NBAs per register per cycle | 10.566 | 9.427 | 0.892 | 1.004 |
  | 100 concurrent assertions, 1,000 writes per cycle | 4.254 | 3.862 | 0.908 | 0.998 |

  The first five rows are the regular corpus. The others were built for
  this change: the clock case, three worst cases where every write opens a
  record and nothing coalesces, and four where values return or repeat
  within a turn. Without the narrow-write snapshot change the worst cases
  cost 3–8% by minimum (every write a waited change 1.056, clocking block
  1.076, array cells 1.059, clock 1.029): that is what the records cost, and
  the snapshot change pays it back on narrow writes. In a model with a
  clocking drive, `##` wait or assertion clock pulse, every published
  signal then kept clocking history, so every written signal got a record;
  history is now limited to the signals those readers name ("Clocking
  history only for the signals its readers name" below). Peak RSS is unchanged; a
  wait-source row grows from 80 to 88 B, a clocking history entry from 56 to
  64 B, and the process record and the wait record keep their sizes.
  Executable size +1.3–1.8%.

### Consumers moved to the check

- **Trade-off:** a consumer called at each write pays for every
  intermediate value but needs no record; called at the check, it sees one
  change per check, but the storage it observes must open a record at its
  first write in a turn.
- **Decision:** each consumer counts itself on its storage's wait-source row
  (`checks`), so `change_begin` opens a record for it and
  `check_consumers_changed` calls it after the waiters. Force reads count
  per expression, a switch control watch and a VPI value-change watch once
  per row. Rows needing a keep-alive share one subscription (`keep`) with
  timing check terminals; a VPI watch keeps its row through its own
  subscription, which carries the count of watches at the check, so the row
  stays 88 B. A `disable iff` condition is a hidden signal written by a
  process sensitive to what it reads (generated C changes only for designs
  with `disable iff`), and its row's value watch calls the disable consumer.
  The check that ends a process turn now runs before net deferral ends, so
  nets the check updates resolve with those of the turn. GCC stopped
  inlining one edge test in `clocking_edge_note` after these changes (the
  clocking-block row ran 5.4% slower, 0 of 10 pairs faster); that call is
  forced inline again.
- **Waveforms are not moved.** Marking dumped variables at the check
  (a wave mark on each dumped row) was implemented and measured: rows with
  `--wave` lost 6–15% (two NBAs per register per cycle +15.1%, 2,000-waiter
  clock +8.4%, array cells +7.2%, every write a waited change +6.8%; 0–2 of
  10 pairs faster), because every write of a dumped variable then opens and
  settles a record, against a hash lookup and a dirty flag per write. Rows
  whose values return within a turn gained (glitch row −70%). It is kept on
  a side branch for a user decision.
- **Evidence:** 10 alternating pairs per row from one fixed path
  (`pairs_fixed.py`), each pinned to an idle CPU, CPU seconds of the model
  process, medians; rows above +0.5% settled with 100 pairs. Base is the dev
  tip the change merges onto; tip has all four moves.

  | Workload | Base s | Tip s | Ratio | Pairs tip faster |
  | --- | ---: | ---: | ---: | ---: |
  | many-masked-20k | 0.261 | 0.262 | 1.005 | 4/10 |
  | many-registers-10k | 0.091 | 0.090 | 0.992 | 57/100 |
  | tasks | 0.074 | 0.075 | 1.002 | see below |
  | wide-values | 0.321 | 0.321 | 1.000 | 50/100 |
  | zero-delay | 0.126 | 0.127 | 1.001 | 3/10 |
  | 2,000 waiters on one clock | 1.492 | 1.487 | 0.997 | 7/10 |
  | Every write changes a waited variable once per turn | 0.284 | 0.271 | 0.955 | 91/100 |
  | Clocking block present, 500 unwaited array cells written per cycle | 0.585 | 0.584 | 0.999 | 6/10 |
  | 256 array cells, each read by an `always @*` | 0.220 | 0.213 | 0.968 | 7/10 |
  | Two NBAs per register per cycle | 9.253 | 9.269 | 1.002 | 4/10 |
  | 100 concurrent assertions, 1,000 writes per cycle | 3.665 | 2.864 | 0.781 | 10/10 |
  | Same rows with `--wave` (10 rows) | | | 0.977–1.016 | |

  Rows with 100 pairs were settled. The `tasks` row read +0.88% (40/100) and
  +1.03% (49/100) with base first, but −0.70% (44/100) with the two
  executables swapped: the harness position costs that short row about
  0.85%, so the change is about +0.2%. The glitch row with `--wave` stays
  +1.3% (22/100) and +1.6% with the executables swapped, while it executes
  0.19% fewer instructions. It uses none of the moved consumers. Cache
  simulation puts the cost in instruction-cache set conflicts: more hot
  runtime, model and C-library lines share the same 4 KiB-periodic sets
  (L1i misses 98M on the base, 165M on the tip). Marking the rarely run
  value-watch helpers cold removes the conflict on this row but creates
  one on the clocking row with `--wave` (3.4M to 37M misses), and leaving
  the VPI consumer out moves it there too (55M), so attributes only trade
  the conflict between rows. This placement effect is not resolved. The
  concurrent-assertion row gains because a write no longer walks every
  concurrent assertion looking for a `disable iff` condition stored there
  (that row has none); only the hidden condition signals carry a watch.
  The R0 record-marker rows (12 packed and string read/write/read-modify-write
  rows) are within 0.966–1.003. Peak RSS is unchanged; the wait-source row
  stays 88 B and a value watch subscription grows from 32 to 40 B (one
  48-byte allocation either way).

### Overridden nonblocking assignments merged in lowering

- **Trade-off:** `q <= 0; if (c) q <= d;` queues, commits and frees two
  updates of `q` where only the last one counts (IEEE 1800-2009 4.6 b).
  Dropping the first in lowering costs nothing at run time, but a consumer
  that sees each write instead of the change at the T1-D11 check could see
  the dropped write, and an update that moves into a branch is repeated in
  the arms that do not override it.
- **Decision:** lowering drops an untimed nonblocking update of a constant
  packed target or of an array element (pure indices) with a pure value
  when a later update of the same target follows in the same statement list,
  or within plain blocks, with only updates, blocking stores with pure
  operands into other storage than the target and what its selectors read,
  and `if`, `case` and blocks of such statements between; an update
  directly followed by an `if`, `case` or block moves into its arms when an
  arm begins with its override
  ([`nba_merge.rs`](../src/sim/codegen/lowering/statements/nba_merge.rs)).
  Kept updates keep their queue order; the target's first write moves to
  the overriding update, the order of a trusted commercial simulator
  (decision T1-D11). Prints, calls, loops and event triggers end the search:
  crossing them would need an analysis of their effects. The merge is skipped for storage a
  `$monitor` names or that keeps sampled history, and for whole models with
  the per-delta dump (`--wave-deltas`), timing checks, sequential UDPs,
  asynchronous `accept_on` or `reject_on`, gated sampled-value clocks, or
  toggle or FSM coverage, whose consumers see each write. A model with the
  default dump merges: its writer records an end-of-step value only when it
  differs from the last record, in registration order (S47-D14), so the
  file is the same with and without the merge (see "Waveform records" below).
- **Evidence:** over the fixture tree the generated C of 5 existing models
  changed in both optimizer modes (three T1-D11 cases, the VPI value-change
  case and an NBA ordering case), all with unchanged output. Those cases
  check the NBA batch at run time, so their overridden updates now take a
  value from a function with a side effect or a run-time-indexed target,
  which the merge leaves alone. Of the timed
  rows only the two-NBA register row changes: the glitch, record and corpus
  rows and both `--wave` rows build to identical code, and in the changed
  row the runtime's hot scheduler functions keep their addresses. Two NBAs
  per register per cycle (1,000 registers, 20,000 cycles): 9.7% fewer
  instructions (callgrind without cache simulation, 99.2 G → 89.6 G; the
  saving is the queue record, its allocation and its commit), and 100 of
  100 alternating pairs faster in both orders, medians 14.55 → 10.77 s and
  14.50 → 10.82 s (CPU seconds under a load of 30–40 from other agents,
  which inflates both; on the base the row ran 9.25 s on a quiet machine).

### Static nonblocking shadows of single-writer variables

- **Trade-off:** every executed nonblocking assignment allocated a queue
  record (256 bytes, a 272-byte heap chunk), pinned its target's value
  scope, copied its value, and the NBA region cloned the value again, wrote
  it and freed both and the record: 16-28% of the instructions of three
  clocked design testbenches, for registers written every cycle. A static
  shadow per variable costs 48 bytes (and the limbs of a wide value) whether
  or not the variable is written, and is exact only where nothing but its
  untimed nonblocking assignments writes the variable and no consumer sees
  each write.
- **Decision:** lowering gives a shadow to each packed variable whose every
  write is an untimed nonblocking assignment of one module `always` or
  `always_ff` procedure outside the update brackets, under the exclusions of
  the merge above (except value-only sampled registrations, which act only
  at the start of a time step) and in no model with the VPI catalog
  ([`nba_shadows.rs`](../src/sim/codegen/lowering/statements/nba_shadows.rs),
  which finds every write with the storage reference walk of
  `opt/passes/storage.rs`). An update applies to the shadow
  (`llg_nba_shadow`, `llg_nba_shadow_selected`); the first of a batch that
  changes the target takes the sequence number its record would have taken,
  and `commit_nbas` writes the shadow once at that position among the
  remaining records, so storages are first written, and their changes
  settled, in the same order (T1-D11, T1-D18). An update that leaves the
  target of a shadow holding nothing as it is touches nothing (T1-D18): one
  of at most 64 bits costs, in the model, a test of the shadow's link and a
  compare of the target's words, whose address the model passes
  (`llg_nba_shadow_v`, `llg_nba_shadow_idle` in `llg_rt.h`; simb-clocked,
  simb-nba-issue); other updates call the runtime, which compares only wider
  values. A whole update passes the address of its value, so no descriptor
  is copied. A commit step per clock domain was rejected: it would move a
  shadow's write past a record issued between two of its updates and so
  reorder wake-ups. The updates that keep a record (array elements other
  than the cells of small arrays, below, nets, reals, native values,
  delayed, event-controlled, bound, held or located updates, excluded
  storage) take a smaller one: a header and the payload of
  their kind in a union, 120 bytes (a 128-byte chunk) with the compact value
  backend. No per-target tunable.
- **Evidence:** every output is unchanged: the fixture tree in the default,
  `--no-opt` and `--vpi` modes (base and tip models built and run whenever
  their C differs), the design testbenches and the perf rows. Two final
  passes against the base, before and after a merge of unrelated work (base
  rebuilt at each), under the load of unrelated jobs on the host: medians of
  three alternating runs of each design testbench, six at a time on separate
  physical cores, and of five batched samples of each perf row on one CPU.
  Design testbenches, first and second pass: `tb22` 2.21 and 2.72 times as
  fast, `tb15` 1.22 and 1.31, `tb28` 1.04 and 1.42, `tb16` 1.27
  and 1.11, `tb19` 1.12 and 1.11, `tb21` 1.20 and 0.93, `tb26`
  0.88 and 1.03, with spreads of up to 49% within a pass. Profiled, the base
  and tip `tb26` make the same calls outside the nonblocking path
  (26.7 M change records, 49.4 M dependency wakes, whose identical code took
  1.9 to 4.2 times as long in the base run as in the tip run), and its
  nonblocking work falls from 3.27 M records to 3.0 M shadow updates (0.2%
  of the time) and 0.19 M records: the slower testbenches' ratios are the
  host's. Perf rows, first and second pass: `rtl_datapath.sv` 15.0% and
  14.6% (narrow) and 14.5% and 14.4% (wide) less wall time, `prio_mux.sv`
  14.4% and 13.2%, the 2,000-register corpus row 13.0% and 14.1%, the masked
  one (no shadow: the smaller record alone) 6.0% and 6.1%, `assertions.sv`
  6.6% and 6.8%, `scheduler.sv` 7.0% and 3.4%. The zero-delay corpus row
  rises by 2.3% and 2.9% (±2% between identical executables), `comb.sv` by
  1.1% and 0.7% and `containers.sv` by 0.3% twice: their sources have no
  nonblocking assignment and their C is identical, so only the runtime
  library differs, and their scheduler loops test the pending shadows a few
  times per time slot; the cause of the zero-delay rise (most likely code
  placement in the runtime's single translation unit) is not isolated and
  is an open item. Memory: a shadow is 48 bytes per variable
  (`tb21`: 14,262 shadows, 1.1 MB more `.data`; the 2,000-register
  row 160 kB) and saves a 272-byte allocation per pending update; the peak
  RSS of every row stays within the 256 kB steps of its samples.

### Static nonblocking shadows of the cells of small arrays

- **Trade-off:** after the variable shadows (above), the queued records of
  the design testbenches were almost all element updates of unpacked
  arrays (`mem[i] <= d`): 14.7 M per `tb28` run, 42.9 M per
  `tb21` run. A shadow per cell costs 48 bytes whether or not the cell
  is written; a memory written a few cells per clock does not repay it, and
  a 1 Mi-cell memory must not get a second copy.
- **Decision:** an array of at most `LLG_NBA_ELEMENT_SHADOW_MAX_CELLS` = 256
  dense packed variable cells, whose every write is an untimed nonblocking
  assignment of an element (any index, any element select) of one module
  `always` or `always_ff` procedure, under the exclusions of the variable
  shadows, keeps a zeroed table of `llg_nba_shadow_t` in `.bss`, one entry
  per cell ([`nba_shadows.rs`](../src/sim/codegen/lowering/statements/nba_shadows.rs);
  the storage walk reports every store into a fixed array). An update sets
  its entry's target to the cell and continues as a variable's shadow
  (`llg_nba_element_shadow`, `llg_nba_element_shadow_selected`), so a cell is
  committed once per batch with its last value where its first record that
  changes it would have been written, by the same merge in `commit_nbas`
  (T1-D11, T1-D18); an unknown or out-of-range index writes nothing, as before. A
  larger array keeps a record per update. The threshold comes from the
  census of the testbenches: arrays of at most 35 cells carry 99.7% of
  `tb28`'s element records, arrays of at most 256 cells 99.5% of
  `tb22`'s and all of `tb15`'s and `tb26`'s; the arrays above it
  (512 to 4,096 cells) are written a few cells per clock, and a table at the
  threshold is 12 KiB.
- **Evidence:** executed updates, counted per site in copies of the models:
  `tb28` 14,742,196 records before, 43,600 records and 14,698,596 cell
  shadow updates after; `tb21` 42,920,643 before, 2,420,616 and
  40,500,027 after. Every output is unchanged: the fixture tree and perf
  designs in the default, `--no-opt` and `--vpi` modes (16 models change, 2
  outputs, both the intended order of the widened merge above), the design
  testbenches and the perf rows. Final pass against the base (3 alternating
  runs per testbench on separate physical cores, CPU seconds, load 3-8):
  `tb21` 46.4 -> 39.1 s (1.19x), `tb15` 1.11x, `tb28` 5.96
  -> 5.43 s (1.10x, all three tip runs below all three base runs), `tb22`
  1.07x (likewise); `tb16`, whose model is identical, and `tb26`
  (0.19 M records) drifted from 15-17 s to 8.5 s within the pass for both
  executables, so their medians (0.88x, 0.78x) are the host's; an earlier
  pass against the previous base gave them 1.00x and 1.02x. Perf rows:
  only `fifo.sv` and `cpu.sv` change their C; every row is within the
  spread of identical executables (median of 5 batched samples between
  -3.7% and +3.8%; the A/A pass gave -3.1% to +4.0%). Memory: `tb21`
  gets 2,711 tables of 19,298 cells (+946 KB `.bss`, +140 KB text, +0.7%),
  and its peak RSS rises by 452 kB (+0.8%: the pages of the written
  cells); `tb22` +242 KB `.bss`, +512 kB peak RSS; `tb28` +52 KB
  `.bss`, +256 kB (one step); the rows stay within their 256 kB steps.
  The runtime grows by 1.1 KB of text in every model.

### Constant cells of several writers

- **Trade-off:** a generate loop whose iterations each update one stage of a
  shared unpacked array (`for (genvar j = 1; ...) always_ff @(posedge clk)
  st[j] <= st[j-1];`) made the array a multi-writer array: every stage update
  queued a record, and no stage could skip an idle turn, since idle-turn
  skipping admits only targets no other process assigns. On `tb06` these
  stages were 84 of the 394 clock-domain members that ran every cycle without
  a read set, with 168 of its 170 queued records per cycle. Treating cells
  separately is exact only when no write can reach another cell than its
  constant index says, and a table of shadows for every cell of a large
  array costs 64 bytes per cell whether written or not.
- **Decision:** an array every write of which selects a constant cell (no
  whole-array store, run-time index or write outside an assignment's target;
  the storage walk reports the cell of each element store) is a set of
  variables. In a dense array (`IrElementShadows::Cells`,
  [`nba_shadows.rs`](../src/sim/codegen/lowering/statements/nba_shadows.rs))
  each cell whose every write is an untimed nonblocking update of one
  procedure keeps a shadow, in a zeroed table of only those cells; generation
  finds each update's entry from the constant index, so a shared body takes
  it from its instance record like any literal, and the runtime is
  unchanged. Arrays whose writes do not all select constant cells keep the
  previous rules (a table of every cell for one writer of at most 256 cells,
  records otherwise); the choice is static per array. Idle-turn skipping
  ([`domain_skip.rs`](../src/sim/execution/domain_skip.rs)) takes such cells
  as separate targets, and a member that reads only constant cells of a
  dense array that running processes store watches those cells alone,
  whatever the array's size (before: the contents marker, or every cell of
  an array of at most 64 cells); a cell no assignment stores stays out.
- **Evidence:** the generated C of 11 of the 38 testbenches changes
  (`tb02`, `tb04`, `tb05`, `tb06`, `tb07`, `tb09`, `tb12`, `tb21`; `tb11`,
  `tb19` and `tb22` only in read sets); the perf rows are byte-identical.
  `tb06`: skippable members 2,487 -> 2,571, read-set entries 21,181 ->
  18,659, 24 tables of 168 cells; per cycle (194,579 cycles) queued records
  applied 169.7 -> 1.7, member turns run 620 -> 544, of them without a read
  set 394 -> 310. Release-built models, 5 alternating rounds on one CPU each,
  host load 6.5-15: `tb06` 20.07 -> 18.83 s (1.07x, paired 1.12x, 4 of 5
  rounds faster), `tb02` 131.3 -> 127.4 s (1.03x, paired 1.12x, 4 of 5),
  `tb05` 32.4 -> 32.1 s (1.01x, paired 1.06x, 4 of 5), `tb19` 1.00x (2 of
  5); peak RSS within 1%. Outputs are the base's on the 11 testbenches
  (default, `--no-opt` and `LLG_CO_DEBUG` builds; `--wave` with its VCD on
  six of them) and on the 11 fixtures whose C changes, in every mode; with
  `--vpi` the generated C is the base's. Of the 310 `tb06` members that still
  run every cycle without a read set, 229 read a net alias view, which
  idle-turn skipping does not watch.

### Waveform records: end-of-step values compared with the last record

- **Trade-off:** a variable changed and restored within a time step (one
  process turn, one NBA batch or a later delta) used to get a record of its
  unchanged value. Comparing each end-of-step value with the value last
  written needs that value kept per identifier code; ordering a step's
  records by registration, so that the file does not depend on the order of
  the writes (and lowering may merge overridden updates), needs a sort per
  step. Either could be paid on the simulation thread or on the writer
  thread.
- **Decision:** the writer thread pays both (`llg_wave.c`, decisions S47-D2,
  S47-D14): it keeps the last written value per registration (the snapshot
  of the written record moves there, no copy), drops an ordinary record that
  repeats it, and sorts each end-of-step batch (insertion sort up to
  `LLG_WAVE_BATCH_INSERTION_MAX` = 16, qsort above). The simulation thread is
  unchanged: one lookup and a dirty flag per write, a snapshot per changed
  variable at the end of the step. Memory: one value descriptor and a flag
  per registration on the writer. The per-delta dump (`--wave-deltas`,
  S47-D15) is a separate runtime archive (`LLG_WAVE_DELTAS`) that queues a
  snapshot at every change and skips the NBA merge, so the default archive
  has no code for it.
- **Evidence:** the ten `--wave` rows (FST), dev tip against this change,
  100 alternating pairs per row in both orders from one fixed path
  (`pairs_fixed.py`), each pinned to an idle CPU, CPU seconds of the model
  process (both threads), medians; generated C is identical except in the
  two-NBA row, which the merge now reaches. Ratio is tip/dev in order A and
  in order B (executables swapped).

  | Workload with `--wave` | Dev s | Tip s | Ratio A | Ratio B |
  | --- | ---: | ---: | ---: | ---: |
  | Two NBAs per register per cycle | 19.52 | 17.61 | 0.902 | 0.902 |
  | Glitch row | 8.06 | 7.79 | 0.967 | 0.972 |
  | 2,000 waiters on one clock | 4.436 | 4.404 | 0.993 | 0.991 |
  | Clocking block, 500 unwaited cells | 1.996 | 1.989 | 0.996 | 0.998 |
  | 256 array cells, each read by an `always @*` | 0.819 | 0.807 | 0.986 | 0.981 |
  | Every write a waited change | 1.168 | 1.167 | 0.999 | 0.999 |
  | Record leaf rows (3) | | | 0.997–1.001 | 0.999–1.005 |
  | Glitch vector row | 0.0769 | 0.0767 | 0.997 | 1.000 |

  The 1.005 (three-field record store) did not repeat: eight more runs of
  100 pairs of that row, four per order, gave 0.994–1.005 with a median of
  1.000 (IQR 0.05 s on 2.18 s), so no row is measurably slower. The two-NBA
  row gains from the merge (one queue record, allocation and commit fewer
  per register and cycle); the glitch row and the cell row gain because a
  value restored within the step is no longer formatted and written.

  The per-delta dump against the default dev model (20 pairs per order,
  same rows; FST size from the default run):

  | Workload with `--wave` | CPU ratio A | CPU ratio B | FST default → per-delta |
  | --- | ---: | ---: | --- |
  | Two NBAs per register per cycle | 4.83 | 4.89 | 177 KB → 104 MB |
  | Record leaf rows (3) | 4.25–5.09 | 4.53–6.32 | 42–79 KB → 8.3–46.7 MB |
  | Glitch vector row | 2.74 | 2.75 | 1.6 KB → 330 KB |
  | Every write a waited change | 1.36 | 1.42 | 4.0 MB → 8.5 MB |
  | Cells, clock waiters, clocking, glitch | 0.91–1.07 | 0.94–1.05 | same; glitch 22 → 140 KB |

  Rows whose variables change once per step cost about the same; rows that
  write a dumped variable several times per step pay one queued snapshot
  and one formatted record per write (a load from other agents widened the
  IQRs of this run to 10–30%, so only the large ratios are significant).

### Clocking history only for the signals its readers name

- **Trade-off:** a clocking drive or `##0` may ask whether its clocking
  event's signal changed earlier in the time slot, after the change. Keeping
  that edge history for every published signal needs no knowledge of the
  readers, but every changed signal then pays a history entry, its index
  growth and a free at time advance, and under T1-D11 a change record per
  turn. Naming the readers' signals at compile time costs one startup call
  per signal.
- **Decision:** lowering collects the storage that readers name
  (`IrModel::clocking_history`): the signal events of clocking drives and
  cycle waits, and the signals of assertion clock pulses. `##` waits name
  the clocking block's event, which answers from its triggered state, so
  they add nothing. Startup registers each one
  (`llg_rt_clocking_history_signal`); publication records history only for
  registered storage and the sequence, sampled-value and assertion clocks
  that register themselves. Registrations persist across time steps (their
  occurrence flags are time-stamped), so time advance no longer walks the
  entries. Recording every signal is gone: validation rejects a reader
  whose signal is not registered, and the emitter rejects a clocking source
  that is not model storage. Generated C loses the former skip call in every
  model and gains one registration per named signal in models with a drive
  or pulse; nothing else changes.
- **Evidence:** 100 alternating pairs per row from one fixed path
  (`pairs_fixed.py`), each pinned to one CPU, CPU seconds of the model
  process, medians, in both orders (base first, then the executables
  swapped); instruction counts from callgrind without cache simulation.
  Outputs are identical. The host carried two other agents' test suites
  (load 25–60), so absolute times are about twice those on a quiet host and
  the spread (IQR 2–17%) hides changes below about 1.5%.

  | Workload | Base s | Tip s | Tip vs base (both orders) | Instructions |
  | --- | ---: | ---: | ---: | ---: |
  | Clocking block present, 500 unwaited array cells written per cycle | 0.960 | 0.487 | −49.3% / −49.6% (100/100) | −45.0% |
  | The same with `--wave` | 3.955 | 2.717 | −31.3% / −30.2% (100/100) | |
  | Three clocking drives per cycle, 64 registers written per cycle | 8.783 | 5.531 | −37.0% / −37.0% (100/100) | −34.5% |
  | 2,000 waiters on one clock | 2.533 | 2.527 | −0.2% / −1.1% | −0.4% |
  | Every write changes a waited variable once per turn | 0.514 | 0.519 | +1.0% / +1.2% | −0.3% |
  | Clocking input `#1step`, read every cycle | 1.746 | 1.763 | +1.0% / +0.8% | −0.2% |
  | Clocking input `#3`, read every cycle | 1.760 | 1.769 | +0.5% / +1.4% | −0.2% |
  | many-masked-20k, many-registers-10k, tasks, wide-values, zero-delay | | | −2.5% to +0.3% | 0.0% and −0.1% (first and last) |

  The three rows that read slower execute fewer instructions and use no
  clocking history in either version. The change shrinks the scheduler's
  code, which moves the hot runtime functions by 64–512 bytes (their 64-byte
  alignment is kept). Inserting one unused 64-byte function into the base
  runtime alone moved the same rows by +0.6% / +0.4%, +1.9% / +0.9% and
  +0.8% / +1.5%, so their difference is code placement, not work; it needs a
  quiet host to settle.

### Hot paths on few cache lines

- **Trade-off:** the step loop, each publication and each check run every
  time step. With every consumer inlined they need no calls, but a step then
  runs a few instructions of each of many cache lines: the waiter walk was
  inlined into four places, and the tests of consumers most designs lack sat
  between the consumers' bodies. The first-level instruction cache was
  nearly full on some rows, so changes that executed fewer instructions moved
  rows by 1–3% through placement alone. Out-of-line copies cost a call each.
- **Decision:** a test of an optional consumer on these paths is predicted
  absent, so that the tests sit together and the bodies behind the hot path;
  a body only some designs reach is out of line (`LLG_OUTLYING`). The waiter
  walk is one out-of-line function, with the waiter lists and the rare kinds
  in helpers of their own; the check settles a packed storage record inline
  and every other kind out of line; the step loop's region-pending tests were
  shared out-of-line functions (since replaced by one mask test,
  [time steps](#time-steps-that-visit-only-regions-with-work)). Outlining alone was measured first and did not
  help: the hot parts only moved, and each new function boundary added
  partly used lines; the predictions are what compacted the paths. No logic
  changed and generated C is identical.
- **Evidence:** cache simulation (callgrind, 32 KiB 8-way L1i) of the
  dev tip against the change, counting 64-byte lines whose most executed
  instruction ran at least once every four time steps. Output and generated
  C are identical (`--gen-only` over the fixture tree, both optimizer modes).

  | Workload | Hot lines | Instructions | L1i misses |
  | --- | ---: | ---: | ---: |
  | Clocking block present, 500 unwaited array cells written per cycle | 194 → 178 | −3.8% | 0.54M → 0.40M |
  | Every write changes a waited variable once per turn | 383 → 357 | +0.5% | 14.4M → 10.2M |
  | Clocking input `#1step`, read every cycle | 352 → 335 | +0.7% | 25.0M → 33.0M |
  | Default-then-override in 2,000 instances (model code dominates) | 304 → 296 | −0.2% | 90.3M → 89.7M |

  In the second row the publication and check functions went from 9.5 KB
  and 6.8 KB with 21 and 18 hot lines to 3.6 KB and 1.3 KB with 11 and 10,
  plus a 1 KB waiter walk with 10; the step loop went from 53 to 39 hot
  lines. Instruction counts move by under 1% either way: the out-of-line
  copies add calls, the predictions remove taken branches. An out-of-line
  body still costs its call on the common path unless the caller tests
  first: the marker routing of a deferred write was out of line at first
  and made the record-leaf rows 1–1.5% slower with 1.35% more
  instructions, until the caller tested for a binding or contents marker
  before the call.

  Wall clock, 100 alternating pairs in both orders on pinned idle cores,
  over all micro, wave and corpus rows: 32 of 38 rows are faster in both
  orders, most by 1.5–9% (every write waited 3.5%, `#1step` 7–9%,
  default-then-override 3% plain and 3.4% with waves, assertions 5%,
  packed and plain record leaves of 16 elements about 4%). Five are within ±0.6%; one is slower:
  writes to an element of a three-element `int` array inside a packed
  struct are 2.3–2.5% slower with 0.08% fewer instructions. That row's
  roughly 400 hot lines are mostly wide part-select arithmetic; the smaller
  runtime moved that code by 9 KB, so two cache sets it now shares with the
  C library's `memset` and `free` carry 13 and 12 hot lines against 8 ways
  (L1i misses 63M → 82M on a shortened copy). It is placement only; a
  generic remedy belongs to that write path, not to the scheduler.

  Placement control (one unused 64-byte function before the clocking
  code): it moves default-then-override by 1.1% on the old layout and
  by 0.3% on the new one, every-write-waited by 1.0% and 0.6%, and the
  `#1step` rows by under 1% on either.

### Concurrent assertion hot parts

- **Trade-off:** every publication of a model with concurrent assertions walked
  all of them to find those its signal clocks
  (`assertion_clock_signal_changed`; since
  [the clock-signal records](#sampled-records-and-clock-consumers-found-by-address)
  only an edge of one of their clocks does), and it also walked all of them for
  asynchronous `accept_on`/`reject_on` controls
  (`assertion_abort_condition_changed`). The fields the clock walk reads
  before it acts lay on 6-8 of the 9-10 lines of the 584-byte record, so 100
  assertions took about 40 KiB per walk, more than a 32 KiB first-level data
  cache. Removing the abort walk alone cut the 100-assertion row's
  instructions by 35% but made it 12% slower: the abort walk read the same
  lines and kept part of them in the cache for the clock walk. A record
  allocated per assertion cannot be made smaller than those lines without
  moving the fields the walk reads.
- **Decision:** the fields the per-publication walks read before they act
  (leading clock and edge, `disable iff` signal, clock gate, extra clocks,
  kind, enable and expect state, accept/reject control) form a 64-byte hot
  part, `llg_assertion_hot_t`. The hot parts of all assertions are one
  cache-line-aligned array in registration order (`g.assertion_hot`). The
  clock walk steps through that array, so the address of the next entry does
  not depend on a load, and it reads one line per assertion: 6.4 KiB for 100.
  It tests the leading clock and the extra-clock count first, since an
  assertion that the signal cannot clock needs no other test. The record
  keeps the other 528 bytes (including the abort-list link) and points at its
  hot part. Only registration grows the array: it doubles and fixes the
  records' pointers. Assertions with an asynchronous control are linked into
  `g.async_aborts` at registration, and a write walks only that list (none in
  most designs). The Observed set enters the assertion pass only while an
  assertion is registered or assertion events are queued. The walk order and
  the actions are unchanged, so outputs and generated C are unchanged.
  Memory per assertion is 64 + 528 = 592 bytes against 584, plus the array's
  spare capacity (at most half of it after a doubling) and one line of
  alignment slack.
- **Evidence:** the dev tip against each step, cachegrind (32 KiB 8-way
  first-level data cache, 64-byte lines) on 100 assertions on one clock with
  1,000 writes per cycle. The outputs of all 46 timing rows are identical, and
  so is the generated C over the fixture tree (both optimizer modes).

  | Step | Instructions | D1 read misses | Clock walk | Abort walk |
  | --- | ---: | ---: | ---: | ---: |
  | dev tip | 28.30 G | 225.0 M | 10.99 G, 61.1 M misses | 9.99 G, 56.9 M misses |
  | hot array | 30.83 G | 68.8 M | 11.61 G, 0.71 M | 11.85 G, 0.90 M |
  | + abort list | 18.90 G | 68.9 M | 11.61 G, 1.59 M | none |
  | + clock first | 12.91 G | 68.9 M | 5.61 G, 1.59 M | none |

  The hot array alone executes 9% more instructions. Narrow fields and the
  index loop add two instructions per visit (19 against 17 when the
  assertion is not clocked), and the abort walk now also starts from the
  array. The clock-first test cuts that visit to 9 instructions. On the rows
  with one assertion (sampled array cells), the steps together remove
  0.1-0.9% of instructions, all of it in the two walks.

  The Observed-set test came last. With every assertion change before it,
  two clocking-input rows without assertions were 1-2% slower. A pure shift
  of the runtime by 64 or 192 bytes moved them on the dev tip by only
  -0.6% to +0.6%, while the changed runtime was 1.0-2.3% slower at all three
  shifts. These rows never execute the changed code, but every Observed set
  entered the assertion pass: 45 instructions over several distant blocks of
  a large function whose layout the record change had moved. The inline test
  costs 4 instructions. Rows without assertions now execute up to 0.9% fewer
  instructions. The only rows above the dev tip in instructions are a
  clocking row and the waveform rows. Their count moves with heap addresses
  (the value-scope address index) or with the timing of the waveform writer
  thread, not with this code. A 48 B to 64 KiB heap shift moves the
  clocking row by up to 4% in either direction, and its mean over five shifts
  is within 0.03% of the dev tip's.

  Wall clock: 100 alternating pairs in both orders on pinned idle cores,
  over all micro, wave and corpus rows. On 100 assertions, steps 1, 1+2 and
  1-3 cut the run time by 35%, 54% and 68%; the hot array alone is 35%
  faster although it executes 9% more instructions. The final change is
  67.5% faster there (2.80 s to 0.91 s). One assertion on a sampled array
  cell (16 or 4,096 cells, packed or not) runs 0.4-3.0% faster, and the
  clocking-input rows without assertions 1.7-2.8% faster. 25 rows are faster
  in both orders, and every other row is within +0.5%. A 0.13 s corpus row
  measured +0.8% in the first pass and +0.2% in a 200-pair rerun.

### Bounded retention of finished work

- **Trade-off:** keeping completed process records and every sampled slot until
  teardown needs no lifetime tracking, but memory then grows with simulated
  time. Releasing them costs a few checks at completion and 8–16 B per sampled
  history node or value-only sampled item for list links and depth.
- **Decision:** completed top-level processes (assertion actions, detached
  spawns) are freed at the next reap boundary; assertion reads register
  the signals they read value-only (see
  [Preponed snapshots of the sampled read set](#preponed-snapshots-of-the-sampled-read-set));
  clocking sources and `$past`/`$rose` domains keep only
  the depth their readers declare (largest input skew, largest `$past` ticks).
- **Evidence:** `perf/values/assertions.sv` (32 lanes), median of 3 wall
  times and heaptrack requested peak heap, identical output:

  | Backend | Cycles | Peak heap before → after | Wall s before → after |
  | --- | ---: | --- | --- |
  | legacy | 200 / 1500 / 6000 | 25.8 M / 189 M / 756 M → 533 K / 538 K / 536 K | 0.42 / 3.32 / 15.33 → 0.28 / 2.08 / 8.33 |
  | compact portable | 200 / 1500 / 6000 | 19.9 M / 146 M / 584 M → 487 K / 490 K / 487 K | 0.32 / 2.67 / 10.93 → 0.22 / 1.85 / 6.73 |
  | compact GMP | 200 / 1500 / 6000 | 19.9 M / 146 M / 584 M → 487 K / 487 K / 487 K | 0.32 / 2.71 / 10.43 → 0.22 / 1.71 / 6.80 |

  Peak RSS at 6000 cycles fell from 851 / 630 / 630 MiB to about 3 MiB. The
  time gain was not profiled; the removed work is a history node per signal
  per slot, and a search of the 324-entry history list on every signal write.

### Models with the VPI object catalog

- **Trade-off:** a model built with `--vpi` or `--dpi-lib` keeps everything an
  application may reach: the object catalog, port connections from a
  variable that other models share, writable gate delays, stopped statement and toggle
  coverage, and, once an application runs, a frame record per framed call.
  The catalog costs compile time, memory and start-up; the kept structure
  costs run time only where it is on the hot path.
- **Decision:** catalog models link position-dependent on Linux with GCC or
  Clang (`VPI_CATALOG_LINK` in [`build.rs`](../src/sim/build.rs)), so their
  catalog pointers need no load-time relocation, and the catalog is
  validated and indexed on the first VPI use that can reach a design object,
  not at a registration ([I/O, VPI](../src/sim/rt/io.md)). Net ports merge
  as without VPI (A21-D6), also when gates or timing checks reserve
  writable delays; `--vpi-port-delays` keeps every port separate for
  applications that give ports delays. Kept on purpose:
  port connections from a variable to a net (A21-D1..D3), because a put or
  force on the sink must not reach the source (IEEE 1800-2009 38.34: a put
  to a net "overrides the resolved value of the net. This value shall
  remain in effect until one of the drivers of the net changes value"), and
  frame records while an application is loaded, because a later `vpiFrame`
  query needs every activation entered since start-up.
- **Evidence:** run time against the same model without the catalog
  (`plain`), with the catalog and no application (`vpi`), and with a no-op
  application that registers one system task (`app`); pinned medians of 9
  interleaved rounds (5 for the long designs), identical output. Besides
  the corpus and `perf/designs`, `mixed_perf`, `udp_perf`, `rec`, `calls`
  and `forks` are local stress designs (netlist stages, a UDP ring, deep
  recursion, task calls, forks):

  | design | plain ms | vpi/plain before → after | app/plain before → after | model C MB plain / vpi | C build s plain / vpi |
  | --- | ---: | --- | --- | ---: | ---: |
  | many-registers-10k | 92.4 | 1.24 → 1.02 | 1.39 → 1.03 | 2.66 / 111.75 | 0.6 / 19.2 |
  | many-masked-20k | 279.2 | 1.10 → 1.01 | 1.14 → 1.03 | 3.70 / 114.24 | 0.6 / 16.5 |
  | tasks | 81.7 | 1.01 → 1.01 | 1.04 → 1.03 | 0.28 / 4.36 | 1.7 / 2.1 |
  | zero-delay | 131.7 | 1.01 → 1.00 | 1.02 → 1.02 | 0.03 / 0.07 | 0.3 / 0.4 |
  | wide-values (400 rounds) | 63.6 | 1.00 → 1.00 | 1.01 → 1.01 | 0.06 / 0.46 | 0.5 / 0.6 |
  | mixed_perf | 689.3 | 1.92 → 1.87 | 1.91 → 1.86 | 1.15 / 17.65 | 8.8 / 11.8 |
  | udp_perf (2,000 UDPs) | 2549.2 | 0.98 → 0.98 | 0.97 → 0.95 | 3.34 / 22.91 | 11.5 / 13.5 |
  | gen64_proto | 3.4 | 1.21 → 1.13 | 1.28 → 1.14 | 0.15 / 1.95 | 0.6 / 0.7 |
  | gen64_probe | 3.4 | 1.20 → 1.12 | 1.25 → 1.26 | 0.15 / 1.95 | 0.5 / 0.7 |
  | cpu | 2.5 | 1.02 → 1.06 | 1.02 → 1.04 | 0.07 / 0.22 | 1.1 / 1.2 |
  | fifo | 2.4 | 1.03 → 1.07 | 1.07 → 1.03 | 0.04 / 0.14 | 0.5 / 0.8 |
  | uart | 2.6 | 0.99 → 0.97 | 1.05 → 1.05 | 0.04 / 0.14 | 0.5 / 0.6 |
  | comb | 2.4 | 1.04 → 1.02 | 0.97 → 1.01 | 0.04 / 0.08 | 0.5 / 0.4 |
  | rec (recursive task) | 2876.0 | 0.99 → 1.00 | 1.04 → 1.01 | 0.02 / 0.04 | 0.2 / 0.2 |
  | calls | 10591.4 | 1.01 → 1.00 | 1.04 → 1.04 | 0.02 / 0.04 | 0.2 / 0.2 |
  | forks | 347.4 | 1.01 → 1.02 | 1.04 → 1.04 | 0.03 / 0.05 | 0.2 / 0.3 |

  Net ports merged in VPI models (A21-D6), pinned medians of 7 interleaved
  runs on a loaded host (load average 8 to 18), identical output: a
  256-stage `input wire`/`output wire` hierarchy (16-bit, depth 3) with
  `--vpi` 17.9 s → 5.3 s (links 768 → 256, the remaining ones from
  variables; net groups 2816 → 768; `model.c` 10.3 → 10.0 MB), and 18.0 s →
  5.4 s with one delayed `buf` added (before, its reserved delay kept every
  link). `mixed_perf` with `--vpi` now merges its selected `q[i]`/`l[i]`
  port actuals like the model without VPI (A21-D5) and runs 2.15 s → 5.78 s;
  the same model with `--vpi-port-delays` (every port a link) runs in
  1.45 s and the model without VPI in 4.2 s, so the cost is that of the
  A21-D5 merge on this design, not of VPI (since removed: "Per-bit delayed
  drivers of shared groups"). The corpus, `udp_perf` and
  `perf/designs` generate identical C with and without the change.

  Model C size is the generated source; C build time is one cold build on
  a shared host. The tiny designs (`cpu` to `comb`) run in about 3 ms, where
  0.1 ms is 4%.

  Attribution, one choice at a time (generated-C toggles, relinks):
  sharing the port links again brings `mixed_perf` (500 stages of UDPs,
  gates and an `always`, clock and enable connected from variables) from
  1.88x to 1.00x, so the kept links are its whole overhead; writable gate
  delays are within noise there, and the statement counters too; without
  the counters `tasks` runs at 1.00 instead of 1.01 and `forks` at 1.01
  instead of 1.03 of plain. Sharing the links changes nothing on the designs
  without such ports (`udp_perf`, `cpu`, `fifo`, `uart`). On
  `many-registers-10k` the position-independent link applied 550,000
  relocations and kept 28 MiB more resident (+22% run time), and a
  registration indexed 60,000 catalog rows and 400,000 expression rows
  (+17 ms). The `gen64` designs keep about 0.4 ms of start-up with the
  catalog. Frame records with an application loaded cost
  up to 5% on call-heavy designs (`rec`, `calls`). Mach-O and PE
  executables still relocate the catalog's storage references at start.

### Packed VPI catalog rows

- **Trade-off:** the catalog's object rows and expression/statement rows
  were C struct initializers (`many-registers-10k`: 60,000 object rows and
  400,000 code rows, 112 MB of C), and parsing them was nearly all of a
  large catalog model's compile time. Packing them into a string-literal
  blob that the runtime decodes moves that work to the first VPI use and
  writes the rows into heap and zero storage instead of reading them from
  the executable.
- **Decision:** catalog models emit the rows packed (`llg_vpi_packed_t`,
  [model lifecycle](../src/sim/emit_c/model/readme.md),
  [I/O, VPI](../src/sim/rt/io.md)): one string pool, varint streams,
  symbol and storage-reference tables. Decoding runs inside the lazy
  indexing step, so models whose run loads no application, or whose
  application only registers system tasks, never decode. Type, dynamic,
  UDP and call-site tables stay initializers (small, or read at start-up).
  Not done: sharing code rows per module definition (each instance's rows
  name its own catalog rows and scopes, so sharing needs a per-instance
  base in every handle and relation). The statement coverage tables are
  packed too (next section).
- **Evidence:** model C compile, `-O3` with the model build's flags, pinned,
  median of 3 (seconds; plain is identical before and after):

  | design | plain gcc / clang | catalog before gcc / clang | catalog after gcc / clang | C MB plain / before / after |
  | --- | --- | --- | --- | --- |
  | many-registers-10k | 0.44 / 0.49 | 14.57 / 13.49 | 2.06 / 1.95 | 2.66 / 111.75 / 29.01 |
  | many-masked-20k | 0.44 / 0.46 | 14.30 / 13.91 | 1.38 / 1.28 | 3.70 / 114.24 / 23.74 |
  | gen64_proto | 0.32 / 0.24 | 0.48 / 0.44 | 0.35 / 0.26 | 0.15 / 1.95 / 0.46 |
  | mixed_perf | 5.08 / 2.72 | 6.42 / 4.76 | 5.17 / 2.94 | 1.15 / 17.65 / 3.87 |
  | udp_perf | 9.24 / 4.34 | 11.28 / 6.78 | 9.47 / 4.39 | 3.34 / 22.91 / 6.00 |
  | tasks | 0.93 / 0.53 | 1.34 / 1.02 | 1.05 / 0.61 | 0.28 / 4.36 / 1.42 |

  What remained on `many-registers-10k` (gcc, by removing one table at a
  time): the statement coverage tables of a catalog model (70,000 counters,
  their item table and the counter pointers in the instance records) about
  0.8 s, since removed (next section), and the blob about 0.3 s. Run time is unchanged (pinned medians of 7
  to 9 rounds within 2% of before on every design, with and without an
  application; models without an application never decode). The first VPI
  use that reaches a design object decodes the object rows before it
  validates and indexes; the code rows wait for the first expression or
  statement query. On a shared host (load 7-13), first use on
  `many-registers-10k` went from 17 to 28 ms, `many-masked-20k` 20 to
  36 ms, `tasks` 0.37 to 0.21 ms, `gen64_proto` 0.25 to 0.57 ms; most of the
  added time is page faults on the object rows, which are now written
  instead of read from the executable. Peak RSS after first use fell
  (`many-registers-10k` 97.5 to 83.2 MB, `many-masked-20k` 181 to
  176 MB), because the code rows are no longer resident until asked for.
  Decoding the code rows on first access costs about 19 ms on
  `many-registers-10k` (400,000 rows, two thirds of it page faults).

### Statement coverage tables

- **Trade-off:** statement coverage (S46-D13; in every VPI catalog model and
  in models whose `$coverage_*` calls can name `SV_COV_STATEMENT`) was one
  `static uint64_t` per statement, a struct row per statement naming its
  counter, file string, position, code row and instance, and in a shared
  body one counter pointer per statement in every instance record
  (`many-registers-10k`: 70,000 counters, rows and record pointers). Their
  parsing and relocation was most of what a catalog model still cost over
  plain after the packed catalog rows, and most of a `$coverage_*` model's
  C. One counter array indexed from one record base moves no work to run
  time; packing the rows moves their decoding to the first query that
  needs positions or instances.
- **Decision:** one model array `llg_scov[N]`; a statement increments
  `llg_scov[k]`, a shared body `llg_scov[(size_t)I->base + offset]` with
  the body's lowest entity as one `uint32_t` record field (bodies share only
  when their relative entities match). The entity rows are a
  string-literal blob in the catalog blob's row layout and varint alphabet
  (`llg_scov_packed_t`, file per change, deltas of line, column, code row
  and instance), decoded by `llg_scov_unpack` at the first scope query,
  database section or VPI statement lookup; the per-entity START/STOP
  offsets are allocated at the first control or merge. The counter
  increment stays one add: GCC and Clang `-O2` load the base once and
  increment `disp(base_reg, index, 8)` for each statement, where the
  pointer form loaded one pointer per statement. Models without statement
  coverage are byte-identical.
- **Evidence:** model C compile, `-O3` with the model build's flags, pinned
  on one core, median of 5 (seconds; load 2-5):

  | design | plain gcc / clang | before gcc / clang | after gcc / clang | after / plain gcc, clang | C MB before / after |
  | --- | --- | --- | --- | --- | --- |
  | many-registers-10k `--vpi` | 0.44 / 0.49 | 2.09 / 1.93 | 0.76 / 0.63 | 1.7x, 1.3x | 28.87 / 16.66 |
  | many-masked-20k `--vpi` | 0.45 / 0.46 | 1.41 / 1.29 | 0.75 / 0.58 | 1.7x, 1.3x | 23.66 / 16.79 |
  | gen64_proto `--vpi` | 0.32 / 0.24 | 0.35 / 0.26 | 0.34 / 0.25 | 1.1x, 1.0x | 0.45 / 0.39 |
  | many-registers-10k + `$coverage_get` | 0.44 / 0.49 | 1.79 / 1.82 | 0.48 / 0.52 | 1.1x, 1.1x | 17.19 / 3.12 |
  | many-masked-20k + `$coverage_get` | 0.45 / 0.46 | 1.13 / 1.19 | 0.49 / 0.50 | 1.1x, 1.1x | 12.00 / 4.06 |

  Run time, pinned medians of 9 interleaved rounds, identical output:
  every design within noise of before or faster (`$coverage_*`
  many-registers-10k 99.0 to 93.8 ms, a statement-heavy loop with 16
  shared instances, about 33 million counted statement starts, 1399 to
  1393 ms and with `--vpi` 1567 to 1410 ms; the same loop without
  coverage 1409 ms). Start-up peak RSS: `many-registers-10k --vpi` 50.9 to
  46.3 MB (plain 46.6), with `$coverage_get` 56.7 to 47.5 MB.

### Preponed images of sampled array cells

- **Trade-off:** a sampled read of `arr[i]` (S35-D1) needs the cell's
  Preponed value. Arrays at or below the descriptor size are plain C cell
  arrays without a write hook. A snapshot per cell in the packed-signal list
  would add a linked-list address search to every sampled read in the
  design. Saving each cell before its first write in a time slot (as the
  descriptor form does) would put a test into every write site of the array:
  procedural, nonblocking, port, force and VPI writes. A full copy of the
  array at each Preponed region needs no write hook and no lookup, but costs
  one cell copy per cell per time slot. Every one of those writes already
  reaches the runtime's publication (or, unpublished, a private Postponed
  store or a quiet VPI put), so the runtime can note the written cells there
  without a test at any write site.
- **Decision:** lowering marks each static dense array that a sampled
  expression selects (`IrArray::sampled_image`: domain samples, assertion
  expressions and `$sampled` arguments). Startup registers a runtime-owned
  image of its cells (`llg_sampled_cells`, `llg_sampled_real_cells`).
  Sampled reads index the image directly. A publication of one of its cells
  lists the cell, and each Preponed region copies only the listed cells (see
  "Images copied per write" below); the first sample copies every cell.
  Descriptor arrays keep their saved cells. Arrays that no sampled
  expression selects, and models without such reads, generate the
  same C as before. The runtime code is out of line, and its context field
  comes last, so that no hot field moves. The only shared-path addition is
  one null test in `sample_preponed_values`, which runs only when the model
  keeps any sampled value.
- **Evidence:** fixture tree, base against tip with `--gen-only` in both
  optimizer modes: every model without a sampled cell read generates
  identical C. Micro designs: one 9-bit cell written per cycle by a
  nonblocking assignment, read by `$past(arr[i])` and by a concurrent
  assertion on a cell bit; the packed-vector design holds the same fields
  in one vector, and the plain design makes the same writes without
  sampled array reads. CPU seconds, 30 alternating pairs from one fixed
  path, pinned to one CPU, medians, in both orders (quiet host, load 3-5);
  instructions from callgrind without cache simulation.

  | Design | Seconds | Instructions |
  | --- | ---: | ---: |
  | 16 cells, 1M cycles: sampled cells | 1.47 | 20.30 G |
  | 16 cells: packed vector | 1.62 (cells −9.3% / −10.8%, 30/30) | 22.02 G |
  | 16 cells: no sampled array read | | 20.75 G |
  | 4096 cells, 100k cycles: sampled cells | 0.83 | 15.93 G |
  | 4096 cells: packed vector | 0.21 | 2.99 G |
  | 4096 cells: no sampled array read | 0.15 | 2.07 G |
  | 4097 cells (descriptor form): sampled cells | 1.01 (before the reset fix below) | 15.01 G; 1.91 G after it |
  | 4097 cells: no sampled array read | 0.14 | 1.95 G |

  The image copy costs 17 instructions per 4-state cell per time slot (0.8
  ns here): 13.9 G of the 4096-cell row, over two slots per cycle. Small
  arrays read in assertions pay less than the packed equivalent, whose
  sampled part selects are wider. For a large array written in few cells per
  slot, the copy dominates; the descriptor form's saved cells cost only what
  the slot writes (see the next paragraph).
- **Descriptor saved cells reset by what was saved:** the save table of a
  descriptor array keeps the capacity its largest slot grew it to, so a
  reset that walked the table cost every later slot about 16k entries after
  one 4097-cell initialisation (13.1 G of the 15.0 G instructions above). The
  table now also lists the positions it filled, and the reset at a slot's
  first save and the growth rehash walk only those: one `size_t` per entry
  of half the table capacity. The 4097-cell row fell to 1.91 G instructions
  (`fixed_sampled_record` 13.12 G to 0.011 G) and its time from 1.01 s to
  0.143 s (−85.8% in both orders, 100 pairs). Every other row has identical
  generated C and runtime paths. The changed text moves later runtime code
  and data, which costs `m_assert` +2.0% / +2.5% with identical
  instructions (its hottest function starts 0xe0 bytes later) and gives
  `m_clocking` 0.4% more instructions through address-hashed indexes after
  data moved by 4 KiB; its time stayed within +0.24% / −0.19%. Moving the new
  code out of line or onto the outlying section did not restore the offsets. Shared runtime rows, 100 pairs in both orders on a quiet
  host: `k1_onestep` +0.41% / +0.43% (instructions +0.20%: an address-hashed
  index probing longer after data moved, and the new null test), every
  other row from −0.13% to +0.40%, and `m_glitch` with `--wave` +0.15% /
  +2.15% (spread 22%, instructions −0.01%).
- **Images copied per write:** the full copy made the 4096-cell row cost
  13.9 G instructions in `sample_preponed_cells`. Now the packed publication
  (`sig_publish`), the real store and the unpublished stores look a written
  address up against the bounds of the image cells and list the cell once per
  sample (`listed` byte and `changed` positions: 9 bytes per cell). The test
  is the word that already gates marked descriptor arrays
  (`fixed_marked_arrays`), so a model with neither runs the same single
  test; within the bounds the address resolves to a stand-in block, and the
  end of the publication finds the image by binary search over the images
  ordered by address. GCC's register allocation in `sig_publish` follows the
  spelling of this test: a lookup with a call spilled one value on every
  publication of every model (+2 instructions each), so the stand-in returns
  without a call; and the count test through a helper or as an `if` added a
  register copy and a jump on about a third of the publications, so it is one
  conditional expression in `sig_publish`, whose instructions then match the
  base on the record rows (`sig_publish` self count equal on `rl_st_3_rd_c`
  and `m_nba2`). Check a record row's executed instructions after a change
  there. `LLG_CO_DEBUG` builds check at every sample that each unlisted cell
  equals its image, which catches a store that bypasses the publication. A store before the first sample needs no hook,
  because that sample copies every cell. Instructions (callgrind, 48 rows:
  the 46 shared rows and two burst rows, dev base against the tip): the
  4096-cell row 15.89 G to 1.97 G (−87.6%; `sample_preponed_cells` 13.93 G
  to 0.007 G), the 16-cell row −1.8%, and `sig_publish` and `change_settle`
  execute the base's instructions on every row without marked arrays. Every
  other row above +0.05% changes by placement: the runtime text grew by
  about 2.5 KiB, which moved the model globals by 96 B to a page plus 96 B,
  and the address-hashed value-scope and dependency indexes then probe
  differently (for example `value_scope_retain_target` +520 M on
  `rl_st_3_rd_c`, +2.3%). The base runtime with its model's globals moved
  to the tip's address by a data pad gives each such row's count to within
  0.001% (`rl_*_3_*`, `rl_st_16_rmw_r`, `m_nba2`, `m_assert`,
  `m_clocking`, `m_cells`, `plain4096`, `zero-delay-default`,
  `many-masked-20k`). `m_glitch` keeps +0.03% from a loop-alignment
  padding change in unchanged code. In models with marked descriptor arrays
  a publication runs 3 to 4 more instructions for the image test.
- **Save tables shrink:** a descriptor array's table of saved cells kept the
  capacity of its largest slot. It now halves after
  `LLG_FIXED_SAMPLED_SHRINK_SLOTS` (64) consecutive saving slots each filled
  below `1/LLG_FIXED_SAMPLED_SHRINK_FILL` (1/8) of it, down to its initial
  16 entries; halving leaves such a slot below a quarter, under the growth
  limit of a half, so it cannot thrash. The test runs once per saving slot
  and only while the table is above its initial capacity. With 32 banks of
  5000 cells, each written everywhere in its own cycle 1000 cycles apart and
  one cell per cycle otherwise, peak RSS fell from 33.3 MB to 14.9 MB (heap
  peak with 8 banks 7.8 MB to 3.7 MB); arrays without bursts are unchanged.
  Each burst after a shrink grows the table again, and the cleared
  allocations of that growth cost these two burst rows +0.5% and +0.7%
  instructions: memory at the peak of a burst is traded for re-growth time
  after it. Wall clock (48 rows, 100 alternating pairs in both orders):
  sarr4096 82% faster, the burst rows 10% and 3% faster, m_worst 2% faster; most other rows within 0.5%. Rows slower by more than 0.5% were timed again against the base relinked with its globals at the new address: m_nba2, plain4096, m_assert, zero-delay and the glitch and worst waveform rows then fall within noise (data placement). k1_onestep (+1.6%), k1_history (+1.0%), svec16 (+1.5%) and m_glitch_vec-wave (+1.9%) stay slower with equal or fewer instructions (k1 rows run identical instruction counts), so the remainder is the placement of the grown runtime code.

### Sampled records and clock consumers found by address

- **Trade-off:** a model with one concurrent assertion registers every packed
  signal for Preponed sampling (3,229-16,459 records in the designs measured
  here). Each sampled read walked the list of all records, each published
  change walked all assertions for their clocks, and each settled change
  walked all sampled-value edge clocks: a read cost O(signals) and a change
  O(assertions + clocks). Walks need no memory; an index costs a table and a
  hash per lookup.
- **Decision:** sampled records (with and without history, and the real
  ones) and the clock signals sit in insert-only open-addressing indexes
  keyed by the signal's address (`llg_address_index_t`, `state.c`). A slot is
  one pointer to the record, which holds its key, and a table is at most
  three quarters full: 11-21 bytes per record (with the key beside the
  pointer and half-full tables it was 32-64 bytes and 2% of the peak memory
  of a model with 16,459 records). The record of a clock signal
  (`llg_clock_signal_t`) lists the sampled-value clocks on it and the
  assertions it clocks, leading or extra, by ascending position in
  `g.assertion_hot`. A publication looks its signal up once
  (`clock_consumers_changed`): a signal that clocks nothing returns after one
  probe, and an edge visits the assertions it clocks in registration order,
  the order of the walk it replaces, so outputs and generated C are
  unchanged. The hot-part array of
  [concurrent assertion hot parts](#concurrent-assertion-hot-parts) stays: an
  edge of a shared clock still reads one line per assertion.
- **Evidence:** callgrind on steady-state windows of seven testbenches of a
  user design with 46-220 assertions each. Before, the sampled read took
  60%, 45%, 22% and 19% of the instructions of four of them, the assertion
  walk 4-14% and the sampled-clock walk up to 13%; after, the read is under
  1.5%, the assertion walk under 4% and `address_index_find` 0.3-0.5%.
  `perf/values/assertions.sv` (500 cycles) executes 35.6% fewer
  instructions. Wall clock, medians of three alternating pairs on separate
  cores, all changes of this and the next three sections together: 120.0 s
  to 21.7 s, 216.5 s to 57.9 s, 125.3 s to 97.3 s and 25.1 s to 13.7 s on
  those four testbenches, and 43.5 s to 33.5 s, 78.1 s to 62.4 s and 36.6 s
  to 33.0 s on the three with few or no sampled reads. Outputs are
  identical.

### Preponed snapshots of the sampled read set

- **Trade-off:** a model with any concurrent assertion or sampled-value domain
  registered every packed and real signal as a value-only sampled signal, and
  each time step copied all of them into the Preponed snapshot: `tb08` spent
  10.7% of its samples in that copy, for 526 registrations and 2 assertions.
  Registering everything needed no dependency collector and covered every read
  of every nested expression. Registering only what is read needs an exact
  record of the sampled reads, or a read of a signal without a snapshot stops
  the run.
- **Decision:** the emitter records each signal it renders through the
  snapshot (now through the image pointers of [Observed passes, sampled reads
  and sampled consumers](#observed-passes-sampled-reads-and-sampled-consumers)) in one `SampledReads` per
  model, reachable from every rendering context (`RCtx`), and renders the
  registrations from it after every body (`registration.rs`). The record
  follows the emitter's own sampled rules, so it is exact by construction:
  assertion and sequence operands, sampled value functions in assertions and
  procedural code, the bodies of functions in their arguments, history domains
  and the global clocking forms record; clock gates, asynchronous aborts,
  disable conditions, free checker variables and call bodies elsewhere read
  current values and record nothing. A run-time select among element signals
  (a scalarized array) records every signal it can select, and a dense array
  keeps its whole-array cell image ([Preponed
  images](#preponed-images-of-sampled-array-cells)). Class properties and
  virtual interface members are read current, as before. A model whose code
  would render a sampled read after the registrations fails to generate. A
  model without sampled reads registers nothing and skips the copy.
- **Evidence:** value-only registrations (packed and real) per model, before
  and after: `tb08` 526 to 6, `tb10` 50,404 to 830, `tb17` 15,522
  to 118, `tb21` 32,866 to 1,362, `tb22` 6,253 to 86, `tb28` 4,993
  to 188, `tb19` 3,155 to 362, `tb26` 11,353 to 6; the model C of
  `tb10` has 15% fewer lines. The self time of `llg_rt_run`, which
  inlines the copy, fell from 37.5 s to 6.5 s of CPU in `tb08`, 12.0 s to 1.2 s
  in `tb10` and 19.3 s to 2.9 s in `tb11` (SIGPROF, one run each).
  CPU seconds, fixed path, medians of three alternating pairs (one for
  `tb10` and `tb11`) against the task's base, with the qualified
  case change (no testbench has one) and the value queue change (only
  `tb19` and `tb10` use value queues) below: `tb08` 167.2 to 125.8,
  `tb10` 164.0 to 114.4, `tb11` 100.1 to 79.1, `tb21` 33.9 to
  27.6, `tb19` 11.4 to 9.2, `tb22` 10.3 to 8.1, `tb17` 14.8 to 12.7,
  `tb28` 3.34 to 2.90, `tb26` 4.38 to 4.25; same outputs, peak RSS
  up to 7% lower. The perf rows are unchanged within noise (only
  `perf/values/assertions.sv` changes C).

### Single-driver nets without resolution

- **Trade-off:** every net write went through the driver interval tree and
  the strength resolver, also when the net has one driver, as nearly every
  net of an RTL design does: about 2,360 instructions per changing write of
  a narrow wire, 14-26% of four testbenches, and a resolved group record per
  net. Plain storage removes both, but must not change what any observer
  sees: z values, strengths, forces, delays, the VPI net objects and their
  drivers, and per-delta waveforms.
- **Decision:** a `wire`, `tri`, `uwire` or `logic` net whose one driver site
  is a strong, undelayed continuous assignment (or net declaration
  assignment) to the whole net is plain storage that the assignment writes
  like a variable, and a port sink that merges with it aliases that storage
  ([`nets/plain_nets.rs`](../src/sim/codegen/lowering/collection/nets/plain_nets.rs)).
  A single driver resolves to its own value, z included. Whatever tells the
  two apart keeps the group: a model with the VPI catalog or `--wave-deltas`,
  a force or release that can reach the net, module paths, timing checks and
  SDF, a delay, a drive strength, a select or concatenation target, a second
  driver of any kind, and three facts found while the bodies lower (a
  strength reader, a constant driver with z bits, a second writer), which
  lower the model again with those nets resolved. A resolved net with one
  driver keeps the compact-backend shortcut: `llg_net_compute_range` copies
  the driver's bits when the net has one driver that can drive both values
  and resolves as wire, wand or wor (`llg_net_single_driver`), and resolved
  bits of at most 64 and the one-bit edge snapshots of a ranged write need
  no registered owner, as in `sig_write_as`.
- **Evidence:** every output is unchanged: the fixture tree in the default,
  `--no-opt` and `--vpi` modes (base and tip models built and run whenever
  their C differs: 245, 245 and 105 models; the four differing outputs are
  two link failures without their DPI library, which differ in the
  runtime's cache path, and two randomize diagnostics of unrelated work
  merged at the same time), the six design testbenches and the 18 perf rows;
  the reduced fixtures of `tests/fixtures/sim/plain_nets` match the
  reference (`quiet_element.sv` follows A20-D7, see its readme). Resolved groups of the design testbenches fall from 5,624 to
  514 (`tb26`), 7,664 to 716 (`tb17`), 2,120 to 328
  (`tb28`), 2,546 to 660 (`tb22`), 987 to 479 (`tb19`) and 27 to 0
  (`tb16`), and `.bss` by 0.15 to 2.0 MB. The function text of
  `tb26` shrinks by 2.5%; the file gains the dynamic symbols of the
  new globals (406 kB). Per-mechanism pass, CPU seconds, medians of three
  alternating runs on separate cores: `tb26` 1.53 and `tb16` 1.21
  times as fast. Final pass with this and the next section: `tb17`
  1.22, `tb28` 1.07, `tb22` 1.07, `tb16` 1.03, `tb19` 1.02 and
  `tb26` 0.95 times as fast, with spreads of up to 66% within a pass
  under the load of unrelated jobs (an A/A pass of one executable spread
  from 37 to 106 s). Perf rows, batched on one CPU: `prio_mux.sv` 14.6% and
  `rtl_datapath.sv` 14.7% (narrow) and 11.1% (wide) less CPU time; the rows
  whose C is unchanged move within their spreads. Peak RSS of every row
  stays within its 256 kB steps (`tb17` 34.6 to 32.9 MB). The
  earlier compact-backend shortcut: a changing write of a one-driver wire
  costs about 1,140 instructions instead of 2,360;
  `perf/values/rtl_datapath.sv` executes 19.5% (narrow) and 19.0% (wide)
  fewer instructions, `perf/designs/prio_mux.sv` 8.8% fewer.

### Nets driven in parts without resolution

- **Trade-off:** the previous section's plain storage takes a net only when
  its one driver is one continuous assignment to the whole net. A net driven
  in disjoint parts (assignments of slices, child output ports, gates,
  generate iterations), or joined bit by bit to port formals (A21-D5), kept a
  resolved group: per driver a group-wide slot with an interval-tree node, per
  changing write a slot compare and a ranged resolution, and a publication
  deferred to the end of the region drain (S2-D11), one more drain round per
  net level. In the 38 testbenches of one user design, 26,173 of 28,564
  groups were written by combinational members, every one with one strong,
  undelayed driver per bit (117,308 driver slots), and 84% of the selected
  driver writes of one testbench changed nothing. A variable cannot take the
  place of such a net: views of formals and parts written by different
  drivers reach its bits through the group's alias list.
- **Decision:** a group that remains once every body is lowered, and whose
  every bit has exactly one strong, undelayed continuous driver and nothing
  that reads its drivers or strengths, is plain (`IrNetGroup::plain`,
  [`plain_groups.rs`](../src/sim/codegen/lowering/plain_groups.rs), decision
  SB-D6). It keeps its `llg_net_t`, alias views, readers and every table, but
  has no driver slot: each driver stores its bits into the resolved value
  (`llg_net_store_bits`, `llg_net_store_bits_v`; [by their
  words](#plain-net-stores-by-their-words)), which takes the members'
  plain-store rule for a part (`comb_plain_part`: mark the readers of the
  changed bits, or publish the part) and refreshes the views that read them.
  Whatever needs the drivers keeps the slots (`Kept`): the VPI catalog,
  `--wave-deltas`, SDF, a wired net type, a delay, a module path, timing check
  or switch, a strength reader, a weak driver, a force or release, any other
  write (a clocking drive, the members of an interface a virtual interface
  may name), a constant driver with `z` bits, and overlapped or undriven bits.
  The writes come from the storage reference walk of the unused-storage pass,
  the one inventory of every store. The previous section's plain storage
  keeps its sites: with it off, `tb26` holds 5,624 plain groups instead
  of 514 groups and 5,110 variables, and its executable 1.14 MB more `.bss`
  and 2.6% more `.text`.
- **Evidence:** every output is unchanged except the intended orders: the
  fixture tree generates different C for 243 models in the default and in
  the `--no-opt` mode (built and run with base and tip) and for none with
  `--vpi`; the outputs differ only for the SB-D6 case and for the order of
  same-time timing-check reports of two `adv_010` fixtures (a trusted
  commercial simulator prints a third order). Every group of the eight
  measured testbenches is plain (from 328 in `tb28` to 3,405 in
  `tb21`); their executables hold 0.04 to 1.39 MB less `.bss` and 0.1%
  to 0.3% more `.text`. Final pass, CPU seconds of alternating base and tip
  runs on separate cores (one pair for the two largest, else medians of
  three): `tb10` 1.70 times as fast (159.7 to 93.7 s; an A/A pair of
  one executable differed by 9.8%), `tb17` 1.30 (15.19 to 11.70 s;
  every tip run below every base run), `tb26` 1.29 (4.89 to 3.79 s,
  likewise), `tb11` 1.09 (one pair; its A/A pair differed by 5.9%),
  `tb22` 1.03 (every tip run below every base run), `tb28` 1.08 and
  `tb21` 1.05 (within their spreads), `tb19` 1.00. Peak RSS falls
  from 64.0 to 61.6 MB (`tb10`) and 19.8 to 18.6 MB (`tb17`).
  The perf rows
  run 1 to 90 ms, within their spreads; of those whose model C is unchanged,
  `testbench_tasks` and `zero_delay_churn` run at parity at a scaled-up size,
  also with 64-byte function alignment, and `scheduler.sv`, which has no net
  and no member, 0.6% and 0.9% slower in medians (0.3% and 1.3% in minima),
  not established beyond its spread. A SIGPROF profile of `tb17`
  takes 20% fewer samples: the deferred flush (16.7% inclusive) and the
  ranged publication of resolved nets (20.0%) are gone; the stores take
  7.7% and the view refreshes 4.7%.

### Net-array cells that store their plain group

- **Trade-off:** a chain of instances connected through an array of nets
  (`wire [15:0] x[N+1]`, `stage u(.a(x[i]), .b(x[i+1]))`) left each cell a
  plain group of its own: an `llg_net_t`, the array alias that publishes the
  cell, the next stage's merged formal as a view, and a dead view of the
  cell's own signal. Each stage's output went through a link member,
  `llg_net_store` and a refresh of three aliases (five signal writes), so the
  reduced workload ran ten times as slow per cycle as the same depth of
  logic through variables, and `llg_net_alias_refresh_all` took 4% to 6% of
  the samples of the dense testbenches. A view reading the resolved value
  directly measured 1.9 times as fast; only dropping the net measured
  five times.
- **Decision:** a plain group that is exactly one cell of a net array, whose
  every signal (driver slots, one-run views such as a merged formal) has the
  cell's type, keeps its value in the cell
  ([`plain_groups/cells.rs`](../src/sim/codegen/lowering/plain_groups/cells.rs),
  `IrNetGroup::stored_cell`, `IrNetArray::stored`). Its signals become the
  cell's variable and storage aliases of it, the dependency names the IR
  holds as text are renamed to the cell (`opt::walk_storage_names_mut`), and
  the group has no `llg_net_t`, view or array alias: its driver is a
  member's store into the cell. The cell starts X (T0-D3). A cell driven in
  parts (one group per part), read by a signed formal, forced, read for its
  strength, a cell of an array a sampled expression selects (its image lists
  the cells publications write), or any group that is not plain keeps its
  net.
- **Evidence:** CPU seconds of alternating base and tip runs, three pairs on
  one core: the reduced workload with 1,024 stages, 20,000 cycles, ran 6.15
  times as fast (5.43 to 0.88 s; 44 us per cycle, 1.35 times the same chain
  through variables); the same chain through variables and through scalar nets
  generate identical C. `tb21` 1.16 times as fast (6.52 to 5.60 s; peak
  RSS 36.7 to 34.6 MB), `tb12` 1.19 (57.9 to 48.8 s), `tb17`
  1.04 (7.27 to 6.96 s), with identical output; `llg_net_alias_refresh_all`
  falls to 0.5% (`tb21`, `tb12`) and 0.1% (`tb17`) of their
  samples. A runtime change that skipped the aliases of a ranged publication
  that read none of the changed bits made them 0.3% to 0.6% faster, inside
  their spreads, and is not kept. The perf rows are unchanged: only
  `gen16_proto.sv` generates different C (0.6% faster, inside its spread), the
  other executables are identical.

### Plain net stores by their words

- **Trade-off:** a driver's store into a plain group built a select plan
  (`sv4_select_plan_*`) or a temporary descriptor for every bit and part,
  and the runtime compared, marked and copied the part as a descriptor
  (`llg_net_store_selected`); the descriptor operations under net stores
  took 11.7% of the samples of `tb17` and 8.7% of `tb10`'s.
  Storing a narrow value by its words from a tree's native branch and the
  descriptor from its exact one, as other word stores do, adds the second
  call at every site: 2% to 21% more generated `.text` in the converted
  testbenches. One form per site instead keeps the descriptor wherever the
  value can hold X or Z, so a store of a signal still writes a temporary.
- **Decision:** the store names the select's low bit (a literal for a
  known constant position, spelled as the index's payload where the low
  bit is the index, so a shared body keeps one record field; else computed
  from the index's words, as [part stores](#part-stores-by-their-words) do)
  and its width. It takes one entry by a static
  fact of its value: `llg_net_store_bits_v` with the words of a known
  constant or of a narrow tree that needs no test, else
  `llg_net_store_bits` with a descriptor, which both branches of a tree
  write ([storage](../src/sim/emit_c/storage.md#narrow-owners)). The
  runtime clips the bits to the net (11.5.1), compares and marks the
  readers of the changed bits on the net's words, and sets them in place
  where no unknown plane appears or goes; the entries are `LLG_WARM`.
- **Evidence:** CPU seconds of alternating base and tip runs, five pairs on
  one core each: `tb17` 1.20 times as fast (paired median; 4.74 to
  3.81 s), `tb26` 1.21 (1.71 to 1.42 s), `tb10` 1.17 (33.3 to
  27.8 s), `tb03` 1.39 (302.7 to 214.6 s), `tb19` 1.02 and
  `tb25` within its spread, with identical output. Generated `.text`
  0.01% to 1.26% smaller, instance records as small as before or smaller;
  peak RSS equal (the peak live heap of `tb19` within 224 bytes). The
  perf rows' generated C is
  identical except the two `many_processes` rows (one record field per
  instance, as before); their runtime's hot and warm functions take one
  page more and move by whole lines. Two rows are slower beyond 1.5%:
  `v_containers` (+3.3% median, +5.6% minimum, 3 of 10 rounds) and
  `v_scheduler` (+3.7% and +2.5% in two passes of five rounds), while
  `v_scheduler_x10`, the same design at ten times the rounds, is 6.3%
  faster: a cost per run, not per event. The rest are within 1.5% or
  faster; three of them only when rerun (`c_tasks` +4.9% then +0.7%,
  `v_assertions` +2.1% then +0.1%, `c_wide_values` +1.7% then +0.2%).

### Selected readers outside the changed bits (not kept)

- **Trade-off:** a publication compares every selected dependency of the
  published vector with its snapshot, also when the write changed none of its
  bits: a vector read in slices by many processes pays one comparison per
  slice per change (4.3% of one testbench in the range comparison and 3.0% in
  the dependency walk). Knowing which bits changed costs bookkeeping on every
  publication and a scan of the old and new values.
- **Decision:** every selected dependency stays compared. A publication that
  carried the span of the bits it may have changed, skipping the selected
  dependencies outside it, was built and measured, and is not kept.
- **Evidence:** the span skipped 17.6% of the selected dependencies that
  `tb26` publications reach, at the cost of 6.2 M scans of 7.4 M words,
  and no measured design ran faster (`tb26` 1.03, `tb16` 0.99 times as
  fast, within the spread). `perf/values/mul65.sv` at 1,000,000 rounds, whose
  model C is unchanged, ran 1.1% to 1.3% slower with it, also with 64-byte
  function alignment, and at parity without it. `selected_readers.sv` and
  `quiet_element.sv` stay as behaviour cases for any later filter.

### Blocking stores to unobserved frame cells

- **Trade-off:** a blocking write to a local used the signal write path
  whatever the local: the runtime looked the cell up in the scope index,
  pinned it with two allocations, published to consumers the frame-cell
  proof had already excluded and released the pin, 720-830 instructions for
  a loop counter update and 10-13% of four testbenches. Skipping publication
  needs a proof that nothing observes the cell.
- **Decision:** the emitter already proves which locals no wait, reference,
  fork capture, monitor, force or foreign code can reach and keeps exactly
  those in frame cells (`frame_cells.rs`). Whole and selected blocking writes
  to such a packed cell are `llg_ba_local`, which keeps the region rules of
  `llg_ba` and the re-evaluation of asynchronous `accept_on`/`reject_on`
  controls and stores the value, about 40 instructions. Heap-backed locals,
  every other target and all locals of a model with the VPI catalog keep
  `llg_ba_from`.
- **Evidence:** the generated C of 308 of 3,471 standalone fixtures and perf
  designs changes, only by this call (3,752 sites, the same models in both
  optimizer modes); none changes with `--vpi`. A 27-iteration function of
  one testbench drops from 56,500 to about 23,400 instructions per call.

### Part stores by their words

- **Trade-off:** a blocking store into a bit or a part of a variable, a
  local or an array cell built a select plan from the index (or cloned a
  target of at most 64 bits, set the bits in the clone and stored it), and
  a value of at most 64 bits went through a descriptor; the cost grew with
  the target's width for a store of a few bits.
- **Decision:** a store of 1 to 64 bits into a bit, a part whose bits do
  not reverse, an indexed part or a one-step packed select names the low
  bit, computed from the index's words in line (INT64_MIN for an X or Z
  index, `llg_nv_bit_low`, `llg_nv_part_low`), its width and the value's
  words: `llg_ba_bits_v`, `llg_ba_local_bits_v` for a proven local,
  `llg_comb_store_bits_v` for a combinational member's output
  ([storage](../src/sim/emit_c/storage.md#narrow-owners)). The runtime
  clips the bits to the target (11.5.1, `llg_nv_window`, shared with the
  plain net stores), returns when they are unchanged and otherwise writes
  them in place through the whole store's effects. A narrow tree computes
  its native word in a statement of its own, so an unoptimized build keeps
  no word in a stack slot of its own per site. Wider selects and longer
  packed chains keep the plan. An automatic body that draws with `$urandom`
  or `$urandom_range` keeps its frame cells: the draws take values.
- **Evidence:** the generated C of 540 of 3,409 standalone fixtures
  changes. Release builds, 5 alternating rounds on one CPU each: the core
  testbench whose random case builder writes `int` locals and parts of a
  wide local runs 1.19x (5 of 5), a second 1.04x (5 of 5) and a third 1.05x
  by its fastest round. The new entries are `LLG_WARM`: 5 of the 19 perf
  rows store parts of variables at all. Marked hot, they moved the hot
  functions after them by 2.8 kB and `prio_mux.sv`, whose generated C and
  called entries do not change, ran 7% to 15% slower in every batch; warm,
  it runs 4.6% slower (median of 10 rounds; 1 of 10 faster). What still
  moves the hot block by 0.6 kB is the inliner: with a second caller,
  `sig_write_selected` and `comb_store_changed` stay out of line, so
  `llg_ba_selected` and its callers shrink, and `sig_write_at` inlines one
  more copy. Out of line, the two word entries the part stores call keep
  `enqueue_region` inlined in `wake_proc_at`.

### Locals of Active-only bodies as C values

- **Trade-off:** `llg_ba_local` keeps the region rules of `llg_ba` and the
  re-evaluation of asynchronous `accept_on`/`reject_on` conditions, so its
  call could not be inlined without exporting region state to models. A
  coroutine's local cell was a frame field and a plain function's cell went
  to routines by address, so the compiler kept even a loop counter in memory
  and re-tested every index it formed.
- **Decision:** a clock domain member's turn and a combinational member's
  settle pass run only in the Active region, and so does a plain function
  that only such bodies call (`execution::MemberFunctions`: no other process,
  helper, non-plain function or model table reaches it). In a model without
  an asynchronous abort (`IrAssertion::asynchronous_abort`) both runtime
  rules are void there, so their blocking stores to unobserved local cells
  are in line (`Frame::active_locals`, `llg_nv_store_words`). A cell that owns
  nothing is read and written by its words everywhere (declaration,
  initializer, formal copy, return, temporaries, narrow trees); a routine
  that reads it by descriptor in such a body gets a pooled copy, so its
  address reaches no routine. A coroutine's such cell is a pooled slot of
  its block: a C local unless a resume point lies in the block, else a frame
  field, named by its address. `for` counters and other locals of these
  bodies then become registers and native loops. Static block variables are
  module storage and keep their stores.
- **Evidence:** two alternating pairs on one CPU each, outputs identical:
  `tb08` 1.28x, `tb06` 1.13x, `tb01` 1.18x (one pair)
  over dev (`persistence/sim-completion/reports/simb-locals-cells.md`). At
  -O0 a task of 100 blocks with locals has the frame of one with 10
  (`stack_bounds/block_locals.sv`; before: GCC 768 to 5,440 bytes).

### Narrow cell reads and leaf conditions from words

- **Trade-off:** a whole element read of 1 to 64 bits in a body its
  siblings share, or where no constant pool holds the element's default,
  cloned the cell into a temporary through a conditional descriptor
  (`valid ? sv4_clone(cell) : sv4_x(..)`), and a signal, element or local
  tested as a condition was passed by value to `sv4_to_bool`, which copies
  the descriptor and tests its width before the planes.
- **Decision:** borrowed storage keeps its type's shape (the narrow-tree
  invariant, `narrow.rs`), so the read puts the cell's words, or the
  default's, into the temporary (`Frame::read_target_bits`), and a narrow
  borrowed value (`Value::shaped`) tested as a condition is true when its
  known-one word is nonzero, the definition of `sv4_to_bool`
  (`narrow_differential_probe.c` checks both against the routines). A tree
  leaf's temporary, whose shape is its exact routine's, and a class view keep
  the routine. A mixed-state aggregate element keeps its copied default.
- **Evidence:** in `tb06` 210 of 212 conditional clones and 2,613
  of 7,484 `sv4_to_bool` calls go; executable text 12,916,982 to 12,600,462
  bytes. Five alternating rounds on one CPU, outputs identical:
  `tb06` 1.06x, `tb08` 1.02-1.04x over the locals change above.

### Narrow trees with X or Z computed in line

- **Trade-off:** the exact branch of a narrow tree, taken when a leaf holds
  X or Z, called a four-state routine per operator through temporaries
  (descriptor copies, shape tests, limb loops for at most 64 bits). In the
  core testbenches that branch runs over 300 million times a run, about
  1,560 times a clock cycle. Inlining the routines does not help: with
  `inline` the core testbenches ran 0.90x to 0.98x, forced inline 0.89x to
  0.90x with 45% more text.
- **Decision:** on the compact backend a tree whose operators and leaves all
  have a form computes that branch from both planes of its leaves
  ([evaluation](../src/sim/emit_c/evaluation.md), `owned/narrow/xforms.rs`,
  `LLG_NX_*` in `rt/value/narrow.h`). Each node writes its A and B words into
  two class scratch words, so no C local is added and an unoptimized frame
  does not grow with the number of statements (nested conditionals add a
  fixed 96 to 160 bytes to the statement-kinds fixture's frame at -O0 and
  about 160 at GCC -O3), and the root goes to the store's words entry, the
  condition or the temporary. Forms read an operand's may-be-one (`A | B`) and known-one
  (`A & ~B`) words, which are `A` and `A ^ B` for an operand the emitter knows
  holds no Z (a literal, a two-state leaf, an operator's result). C operators
  per node, general and without Z: AND 5 and 3 (`M & M`, then
  `r & (Bx | By)`), OR 10 and 6 (`M | M`, then `r & ~(Kx | Ky)`), XOR 3,
  XNOR 4, NOT 2,
  arithmetic 4 or 5 besides the native operation, a condition's truth 3 and
  2. Covered: arithmetic, bitwise, reduction, equality, relational, logical
  and conditional operators, constant and run-time shifts, bit and indexed
  part selects at run-time indices, division and remainder by a nonzero
  constant, joins, parts and conversions, with element reads of cells as
  leaves. The choice is static per tree: a leaf that is another tree's
  temporary its routines filled, an indexed select of a wide base, a wide
  comparison or reduction keeps the routines, and so does the legacy backend, a
  development reference. The routines stay the definition:
  `narrow_differential_probe.c` checks every form on all 16 pairs of bit
  values (and the 9 without Z) at every width and sign and on random
  operands, on the legacy, portable and GMP kernels, and a test-only audit
  runs a fixture model that compares each form with the routines.
  - Not taken: OR from its known ones kept in a third scratch word, 9
    operators instead of 10 for a general operand at the cost of a store.
- **Evidence:** release builds, alternating rounds on one CPU per core,
  outputs identical, base the tree before this change: the core testbench
  1.24x (5 of 5), the top-level one around it 1.12x (5 of 5), a long run of
  the core 1.23x (one round each), a fourth 1.08x (4 of 5), a 3-second one
  0.98x (2 of 5, 1.05x by its fastest round); the core testbenches' peak RSS
  is 0.8 to 1.3 MB lower. Their generated C grows 4.1% to 4.5%, executable
  text shrinks 31% to 32%, and the core's calls to the routines go from
  15,193 sites to 4,625. The forms take 99.65% and 99.45% of the exact
  branches the two core testbenches run; signal reads held in a temporary
  take most of the rest. One of the 19 perf rows keeps its executable; in
  the four that moved most the exact branches run at most 96 times (the code
  moved, not the work): `prio_mux.sv` moved +6.3%, +3.7% and +0.8% in three
  passes and `many_processes.sv` registers +2.0% and +2.2%, within the
  spread of their rounds; the rest move -6.5% to +1.5%.

### Case items, net alias reads and two-state conversions in line

- **Trade-off:** after the narrow trees took their in-line forms, the core
  testbench (`tb06`) still called the four-state routines outside them, per
  run: 63.7 million reads of ports bound to parts of resolved nets (each
  cloned the alias's value into a temporary, which also kept every tree
  reading it on the routines), 6.1 million case-equality compares and 4.9
  million two-state conversions.
- **Decision:** on the compact backend (`owned/narrow/xforms.rs`; the legacy
  backend keeps the routines):
  - a constant case item of a narrow selector's width is compared with both
    planes of the selector (`LLG_NX_SAME`, `LLG_NX_CASEZ`, `LLG_NX_CASEX`),
    and an exact case of known items compares none once the selector has an
    X or Z bit, which no known item case-equals (12.5);
  - a net alias is read in its visible cell, which `llg_net_alias_read`
    clones and the alias's refresh keeps at the signal's shape, so it is a
    tree leaf read in place;
  - a two-state conversion of a narrow value of its shape is `LLG_NX_K` of its
    planes, and a known constant or a tree whose root converts is not
    converted again.
  The forms read a descriptor's words, so they need its shape: copies of
  storage and alias cells, and tree temporaries both of whose renderings put
  the planned shape, are `Value::shaped`; a case selector a routine filled
  is tested with its shape (`LLG_NV_TB`) and keeps the routine compares.
  - Not taken: skipping the planes of an arithmetic subtree under an X
    operand, a demanded-bits leaf test and lazy interior masks. On `tb06`
    the exact branches run 33.9 million times a run; those with an interior
    arithmetic node 15.3 million, those whose tree drops leaf bits 7.4
    million, each a few C operators, under 0.2% of the run's time; reading
    another tree's temporary in place reached 0.2 million.
- **Evidence:** release builds, alternating rounds on one CPU per core,
  outputs identical, the first two rounds under a busier host: `tb06` 1.09x
  by median CPU time (paired 1.07x, 4 of 5), `tb05` 1.05x (paired 1.04x, 5
  of 5), `tb08` and `tb19` 1.04x, `tb02` 1.36x (one round). On `tb06` the
  alias reads fall to 1.6 million, the case compares to none, the two-state
  conversions to 1.8 million, and trees that now take their forms drop the
  truth tests of routine results from 88 to 31 million and values built
  from a word from 25 to 12 million. Generated C shrinks 0.4% to 0.7% and
  text 1.3% to 1.8%. Nine of the 19 perf rows keep their executable; the
  rest move -6% to +5% within a spread of 7% to 40%, and the two above +1.5%
  after ten rounds measure -0.1% and +0.3% over 16 rounds of 10 runs.

### Short circuits with effects, condition temporaries and call leaves

- **Trade-off:** after the case items, alias reads and two-state conversions
  went in line, the core testbench (`tb06`) still called, per run, 31.1
  million truth tests of temporaries (`sv4_to_bool_at`: short-circuit results,
  copies of cells and sampled images, tree temporaries), 12.2 million values
  built from a C word, 6.3 million `&&` routines and 4.8 million unknown
  tests. Most came from short circuits whose right operand calls
  (`valid && ($urandom_range(...) >= t)`), which no tree may hold, and from
  function and system function results that no tree read in place.
- **Decision:** a static choice per site, on the compact backend
  (`owned/narrow/xforms.rs`; the legacy backend keeps the routines):
  - a short circuit whose right operand has effects tests its left operand
    by its words, puts the decided bit in place (11.4.7: a known false left
    operand of `&&` skips the right one, an X one evaluates it) and combines
    both operands' planes with the trees' logical forms when both keep their
    shape (`Frame::logical_form`);
  - a condition tests a narrow `shaped` temporary by its words, and an
    ambiguous conditional chain takes its state from them;
  - a call, system function or container method that both renderings
    evaluate first (a tree's first operand, through unary and binary
    operators and conversions) is a tree leaf, evaluated before the tree
    renders so a chain of them nests no rendering frames;
  - integer results of system functions and container queries, `$urandom`,
    `$urandom_range` and packed results of subprograms rendered here (not
    imports or dispatched overrides: their return variable or depth guard
    puts the type's shape, and a two-state one holds no X or Z) are `shaped`,
    so trees read them without a shape test, and the two-state ones without
    an unknown plane; copies of storage, alias cells and sampled images put
    their words.
  - Not taken: passing a net alias's visible cell in place to a callee that
    only reads it. It needs a proof that the callee neither writes, forces
    nor exports the net while the call runs; copying the cell's words in line
    already removes the 1.6 million `llg_net_alias_read_to` calls.
- **Evidence:** release builds, alternating rounds on one CPU per core of a
  quiet host, outputs identical: `tb06` 1.03x by median CPU time (paired
  1.03x, 4 of 5; short of the 1.04x aimed at), `tb05` 1.02x (4 of 5), `tb19`
  1.06x (5 of 5), `tb08` 0.99x by median and 1.00x by minimum (1 of 5),
  `tb02` 1.00x (one round). On `tb06` the truth tests of temporaries fall
  from 31.1 to 0.1 million, values built from a word from 12.2 to 0.04
  million, `&&` routines from 6.3 million to 1 thousand, unknown tests from
  4.8 million to 4 thousand, inequality and ordering routines from 5.6
  million to 5 thousand, alias reads
  from 1.6 million to none, two-state conversions from 1.8 to 0.2 million
  and copies from 13.6 to 4.8 million. Generated C grows 0.5% (the forms
  spell both planes), executable text shrinks 0.6%. Three of the 19 perf
  rows keep their executable; the other 16 move -3.9% to +0.7% by median
  over five rounds.
  An unoptimized `llg` evaluates a chain of calls as arguments of calls (a
  tree whose first leaf is a call) at about the stack cost per level it had
  before: the first leaf is evaluated ahead of the rendering
  (`Frame::narrow_render_tree`).

### Released heap value scopes kept for reuse

- **Trade-off:** a heap value scope is two allocations, the node and its
  cells. Every assertion evaluator call and every block with temporaries
  opens and closes one, so the allocator took about a tenth of the
  instructions of assertion-heavy models. One allocation for both was
  measured first: it is as good where scopes open and close one at a time,
  but blocks of 160 bytes and more leave the allocator's fast bins, and a
  burst of scopes (2,000 clocked processes waking together) then executed
  3.6% more instructions. Releasing a scope also probed the clocking history
  index once per cell.
- **Decision:** the most recently released scopes of each cell count below
  `LLG_VALUE_SCOPE_CACHE_COUNTS` (9) wait, node and cells, in a cache of
  `LLG_VALUE_SCOPE_CACHE_DEPTH` (4) per count for the next scope of that
  count (`value_scope_cache_keep`); a burst beyond the depth allocates as
  before, with the block sizes it had. A native object shares its node's
  allocation, as private cells already did. The clocking history index keeps
  the address bounds of its registrations; forgetting storage outside them,
  which scope cells are unless a wait named one, is one comparison
  (`llg_clocking_forget_signal`). The cache holds at most 36 blocks of up to
  290 bytes; the peak memory of every measured row is unchanged.
- **Evidence:** the 2,000-register corpus row executes 0.7% fewer
  instructions than the base (3.6% more with one allocation per scope) and
  `perf/values/assertions.sv` 4.7% fewer than with one allocation per scope
  (35.6% fewer than the base). Over 18 rows (`perf/designs`, corpus and
  value workloads) every output is identical and peak RSS is within one
  256 KiB heap step of the base in both directions; 17 rows execute fewer
  instructions and one start-up row of 0.7 million executes 0.3% more
  (2,100 instructions: the release of the new tables at cleanup and changed
  inlining in the write path).

### Value scopes only where an owner registers

- **Trade-off:** the emitter opened value-scope bookkeeping wherever an owner
  might register: every lexical block and every call with arguments took a
  mark and ended the scopes since it on each exit, every proven frame cell
  registered a scope node, and every frame's evaluator temporaries entered
  the exact-pointer address index (a hash insert and remove per cell, and a
  clocking/change forget at release). Deciding per region needs the emitter
  to recognize the runtime calls that leave an owner registered, a list it
  shares with the runtime's contract (`llg_rt.h`, `regions.rs`); a region's
  owners are known only once its code is emitted, so marks and jump ends are
  placed from tokens when the body is taken.
- **Decision:** a cell that owns nothing (a compact packed local of at most
  64 bits or a real, outside a VPI catalog model) registers no node; a block
  or call takes a mark only when code emitted in it registers an owner, and a
  jump ends the scopes since the outermost owning region it leaves
  ([evaluation](../src/sim/emit_c/evaluation.md#value-scope-regions)); a
  frame's temporaries open with `llg_value_scope_begin_temporaries`, outside
  the index and the forget, still cached and unwound. A frame that owns
  nothing at all still takes its base mark and a temporaries scope: neither
  is on a hot path of the measured rows.
- **Evidence:** the six design testbench models declare 12,452 marks instead
  of 36,478 and 46 frame-cell registrations instead of 511; their model C
  fell from 57.9 to 55.4 MB and every testbench image's text shrank.
  Profiled runs: `tb19` took 48 million marks instead of 235 million,
  ended scopes 48 million times instead of 232 million and opened 4.2 million
  indexed scopes instead of 48 million (44 million temporaries scopes went
  outside the index); `tb26` took 4.9 million marks instead of 135
  million and registered 0.4 million frame cells instead of 22 million. CPU
  time against the base (median of three pinned pairs): `tb19` 1.33x,
  `tb22` 1.18x, `tb28` 1.13x, `tb21` 1.04x, `tb16`
  1.02x, `tb26` 0.96x; identical binaries differed by up to 1.22x on
  this host, and with every function 64-byte aligned `tb26` ran
  0.98x by median and 7% faster by minimum. Of 18 perf rows, 12 ran faster
  (`c_tasks` 17.7%, `c_many_masked` 9.3%, `c_many_registers` 8.6%,
  `v_assertions` 5.6%) and one equal; five ran up to 2.6% slower in that
  pass: four 1.4 ms rows dominated by process start-up and `v_mul65`, whose
  models only lose marks and nodes. Aligned rebuilds turned three of them
  faster; the other two have equal or lower minima over repeated pairs.
  Outputs are identical over every fixture in default, `--no-opt` and
  `--vpi` modes; peak RSS stayed within one 256 KiB heap step, lower for
  eight rows.

### Combinational members

- **Trade-off:** every continuous assignment, port link and combinational
  procedure is a process of its own, woken into the Active queue behind the
  processes already waiting there. Logic whose inputs change in several turns
  was evaluated once per turn, in an order that alternated between wakes
  (a re-armed wait moves to the head of its source's list), and a waiter could
  read a half-settled output. Each evaluation also paid for its wake (unlink
  the wait, queue the process), the re-arm (copy the list, relink every
  subscription, take the snapshot of every selected dependency again: 10% of
  the instructions of a combinational testbench) and, for each stored target
  with a waiter, a change record and its check (14%). One generated function
  per cluster would remove the process as well, but a cluster crosses
  instances through port links, so it would undo the sharing of instance
  bodies (one study measured 60.9 MB of generated code against llg's 5.4 MB
  for one testbench), and with operators that are calls on value descriptors
  the C compiler could keep nothing in registers across the members anyway.
- **Decision (first form, replaced):** the process and its generated body
  stayed; a woken member joined the queue of its rank (its level in the
  member def-use graph), the Active region ran the lowest pending rank before
  its own queue, a member's dependency wait stayed registered, and a member
  that was one assignment to one target marked its readers at the write. A
  unique rank per member (a topological position) cost the same and was
  rejected: it reorders members that have no path between them, so a
  sequential UDP or a value-change callback behind two unrelated assignments
  saw their outputs change against the order of the writes (five suite
  failures and a difference from a trusted commercial simulator). With levels
  only a dependency reorders evaluations.
- **Decision (current, simb-assign):** a member is no process but a model
  function (`owned::model::member_function`, `src/sim/rt/scheduler/
  combinational.c`), shared between instances like a condition evaluator
  (its record through `context`), so sharing and model size stay. Each member
  describes once, at registration, its dependency list and the packed
  signals it stores; the runtime builds one fanout per storage address (the
  members reading it, with their bits) and one permanent subscription at the
  tail of that storage's wait-source row. One settle pass, the turn of one
  runtime process, evaluates the marked members lowest rank first. A
  member's store (`llg_comb_store`) marks the readers whose bits changed and,
  while the row's only subscription is the members' and no per-write
  consumer names the target, is a plain copy: no change record, row lookup,
  publication, wake, queue or re-arm. Any other writer publishes, and the
  subscription marks the readers. That plain-store rule is one classifier
  (`plain_store_rule`), so that other writers take it instead of a rule of
  their own: the nonblocking commit of a register without a row takes it with
  no reader to mark (below, "Nonblocking commits of registers nothing
  observes"), one whose row has only the members' subscription as a member's
  store (below, "Nonblocking commits of registers only combinational members
  read"), and a writer whose stores only merged code reads would register
  its targets as outputs and store through `comb_plain_store`, which is also
  the mark that brings the scheduler back to the Active region for the pass. The ranks, the time-0 hold and the order of
  marks within a rank keep decision T1-D15. Every eligibility rule is a
  compile-time fact per process; nothing falls back at run time, and the old
  process-member path is removed. In a model with the VPI catalog a
  procedure is a thread (37.40) and stays a process; its continuous
  assignments and links are members.
- **Evidence (first form):** wall time is the median of alternating base and tip runs
  pinned to one CPU; instruction counts are whole-run callgrind counts (no
  cache simulation, fixed `getrandom`, empty environment). With members:
  `perf/values/rtl_datapath.sv` takes 23.6% (narrow) and 23.2% (wide) less
  wall time and `perf/designs/prio_mux.sv` 17.4% less (22.9%, 21.9% and 5.0%
  fewer instructions; `gen64_proto.sv` 4.1% and `gen16_proto.sv` 2.7% fewer).
  Ten testbenches of 37 to 18,355 startup processes run 1.01 to 1.23 times as
  fast, median 1.07; the fastest has 9,606 members among 10,025 processes, in
  14 ranks, and its instruction shares before and after are arming 7.9% and
  2.9%, wake and queue 5.3% and 3.5%. The three that gain 2% or less spend
  their time in nonblocking updates, allocation and value operations. Rows
  whose processes are no members show no wall change outside their spread
  (they run 3 to 13 ms). In instructions they pay the two tests: 0.07% to
  0.49% more over eight rows (`zero_delay_churn` 0.49%, `scheduler.sv` 0.40%,
  a third of it the in-place comparison of selections that change at every
  publication, `many_processes` registers 0.36% and masked 0.30%, the others
  0.13% and less), and four designs of under a million instructions pay the
  startup (the rank queues and the one sort of the registrations): 0.06% to
  0.33%. Peak RSS is within one 256 KiB step on all 18 rows. Generation
  executes 0.17% to 0.19% more instructions; model C grows by 0.1% to 3.3%
  (the table). Outputs are identical on ten testbenches and 17 rows.
  `perf/values/assertions.sv` releases its reset with a blocking write at the
  clock edge; the write now reaches the lanes through their port links in
  that edge (decision T1-D15), which changes its cover count from 2,706 to
  2,713, the count a trusted commercial simulator prints.
- **Evidence (current form):** CPU time of alternating base and tip runs of
  release builds pinned to one CPU, against the first form. Testbenches of a
  user design with 982 to 40,028 members run 1.02 to 4.1 times as fast: the
  largest (40,028 members in 11 ranks) 3.0 times (396 s to 132 s; peak RSS
  94 to 63 MiB), where waking and re-arming members took 6% of the time and
  the settle pass now takes 1.6%; the others 4.1, 3.4, 1.2, 1.18, 1.14 and
  1.02 times. Base runs of three of them spread by 1.6 to 2.7 times from run
  to run while the tip's stayed within 10%, so these factors are ranges (one
  of them, 1.2, is not established beyond its sign). `prio_mux.sv` runs 1.23
  times and `rtl_datapath.sv` 1.44 (narrow) and 1.38 (wide) times as fast.
  Rows without members are no slower than 1.6% at a scaled-up size with
  64-byte function alignment; at the default alignment one is 3% slower
  (`many_processes.sv`, masked).
  Outputs are identical on the seven testbenches and 18 rows, and the model
  sweeps differ only in the three `--vpi` orders above. Generation of the
  largest model takes 14% less time (117 s to 100 s) and its C build about
  the same (67 s to 64 s, 14 jobs) for 3.6% fewer lines of C, but its
  executable grows by 9% (the member table holds 32 bytes per member, and
  each member function carries its describe block); executables of the
  others change by -7.8% to +7.4%.

### Member fusion

- **Trade-off:** a combinational member that only computes an intermediate
  for other members of its instance costs a whole evaluation of its own (the
  take from its rank's queue, the call, the store and the walk of its
  readers) for a value only that logic uses. Computing the intermediates
  inside the logic that reads them saves all of that, but the reading logic
  is then woken at the write of an input instead of at the intermediate's
  store, so evaluations of one level of the logic, and the waiters behind
  them, change order (decision T1-D17); the intermediates' variables are no
  longer written, which VPI, waveforms or a hierarchical reference would see;
  and a change of any input evaluates the whole group, where alone only the
  members on the changed path were evaluated.
- **Decision (simb-fuse):** groups of one instance whose intermediates
  nothing else can observe (`src/sim/execution/fusion.rs`, readme), at most
  `LLG_FUSE_GROUP_MEMBERS` (16) members, in models without the VPI catalog
  or waveform support. Every member evaluates alone through the time-0 hold,
  so time 0 is unchanged; then the runtime points the absorbed members'
  fanout entries at their roots and roots evaluate their fused bodies
  (`llg_comb_fuse`, `llg_comb_fused`). The settle pass and the member table
  are unchanged, so a model without groups pays nothing: its generated C is
  the same as before and the runtime's hot code is the same instruction for
  instruction.
- **Evidence:** groups absorb 40.9 % (`tb17`, 4,458 members into 3,098
  groups) and 38.8 % (`tb10`) of the member evaluations, 5.3 % in
  `tb21` and 4.6-4.7 % in the dense testbenches; a group root runs about
  as often as it did alone (`tb07`: 8.19M to 8.25M evaluations, 4.6 %
  fewer evaluations in all). Alternating runs on one CPU of a quiet host:
  `tb17` 1.093x (5/5 pairs faster), `tb10` 1.080x (3/3),
  `tb21` 1.008x (5/5), `tb07` 1.007x (4/5), `tb12` 0.997x
  (2/3, within noise); a chain of 1,024 single-reader stages 11.3x, 4.5x when
  its input changes once in 16 cycles. The perf rows stay within 0.5 % but
  `v_rtl_narrow` (-6.3 %) and `v_scheduler_x10` (-1.1 %), with the same peak
  RSS; the testbenches' RSS grows by up to 0.9 %. Generated C grows by 3.3 %
  (`tb17`) and 2.9 % (`tb10`), at most 0.8 % elsewhere and
  10.7 % on the chain (the group table and a root's second body); the C build
  by 6.0 % on `tb17` (its link-time optimization) and 30 ms (12 %) on
  the chain, at most 1.8 % elsewhere.

### Generate-loop siblings

- **Trade-off:** the iterations of one continuous assignment of a generate
  loop are members of their own (T1-D15), each paying a take from its rank's
  queue, a call, a store and a walk of its readers, while all of them read
  slices of the same vectors and store parts of one target; in `tb03`
  four fifths of the members are such iterations. Evaluating them as one
  member saves that machinery and stores the target a word at a time, but a
  change of any iteration's input evaluates all of them, their waiters run
  where the group is evaluated (decision T1-D19, as T1-D17), and the group's
  root carries the code of all its iterations.
- **Decision (simb-sibling-vectors):** the iterations of one statement of
  one instance join one card 7 group when they read the same sources and
  store constant parts of one storage or whole nets of one declaration; a
  source is a storage, or the outputs of another statement's iterations that
  qualify the same way, so the levels of a reduction tree stay siblings. A
  group holds at most `LLG_SIBLING_GROUP_MEMBERS` (256) members, its roots
  have one rank, and the root stores each run of contiguous parts in one
  store of at most 64 bits; when the time-0 hold ends the runtime merges the
  root's consecutive reader entries whose bits touch, so a change of a
  shared source walks one entry per group, not one per iteration. Iterations
  that read storage of their own keep their own evaluations, because a group
  would evaluate all of them for one register's change. Card 7's
  observability rule applies: no groups with the VPI catalog or waveforms.
- **Evidence:** groups absorb 20,384 of the 25,830 members of `tb03`
  (8,736 with card 7 alone), 6,302 of 14,645 in `tb06` (3,010) and 737 of
  4,512 in `tb07` (190). Without the merged reader entries the walk of the
  absorbed iterations' readers kept most of the cost (`tb03` profile: 65.6 s
  in it against 24 s with one entry per group), and in a prototype storing
  each iteration's part on its own instead of a word at a time ran at 0.80x.
  Alternating runs on one CPU, 5 rounds: `tb03` 1.88x (240.2 s to
  128.0 s, 5/5 faster), `tb06` 1.13x (5/5), `tb07` 1.01x (3/5; its
  combinational work reads a register per lane, and grouping those
  iterations as well measured 0.96x), `tb19` 1.02x (3/5); peak RSS within
  0.1 %. No perf row changes beyond its spread: the four rows above +1.5 %
  (+2.1 % to +6.6 %, spreads 5-19 %) generate the same model C and form no
  groups, so only the runtime's cold grouping code differs. Model C build
  time +2.4 % (`tb03`) and +1.7 % (`tb06`); a loop of 10,000 iterations
  adds 13 % to generation and 44 % to its model C, since each root's body
  holds its iterations.

### Copies read at their source

- **Trade-off:** a continuous assignment whose value is just another
  storage, a constant select of one or a constant cell of an array (a copy:
  a lane's slice of a bus, a renamed port, a cell of a net array) is a
  combinational member of its own (T1-D15) with storage of its own: each
  change of its source pays a take from its rank's queue, a call, a store
  and a walk of its readers before any reader runs. In the dense and
  attention testbenches such members are a large part of all evaluations.
  Reading the source in the copy's place removes that work and the
  storage, but readers then wake on what the copy waited on, the copy's
  target can no longer be dumped or reached through VPI, and at time 0 a
  reader sees the source where it could have seen the target's start value
  (decision T1-D20).
- **Decision (simb-copy-forward):** on the finished IR, in a model without
  the VPI catalog and without waveform support, a copy of a module instance
  loses its process and its target's storage when only processes of that
  instance name the target, by value or in the sensitivity list of a
  continuous assignment, gate, `always_comb` or `always_latch` without a
  delay (`src/sim/codegen/lowering/copy_forward.rs`). Readers read the
  copy's value, converted to the target's type, and wait on its
  sensitivity; chains collapse. Targets that anything else observes stay:
  hierarchical names, `force`, assertions, sampled values, clocking blocks,
  `$monitor`, `$strobe`, subroutines, waits in a body, other instances and
  port connections, a reader that stores the source with a blocking
  assignment, and net-array cells the design names otherwise than at
  constant indices. Generate iterations that shared a copy as an
  intermediate no longer join one group through it (T1-D19): each
  statement that stores a target forms a group of its own.
- **Evidence:** copies forwarded: 16,200 in `tb10`, 10,724 in `tb03`,
  5,408 in `tb04`, 4,636 in `tb05`, 4,609 in `tb02` and `tb06`, 2,219 in
  `tb07`; most copies kept are named by a hierarchical name, an assertion
  or a sampled value, or read through a port. Member evaluations, counted
  per member over a run: `tb07` 296.5M to 127.0M (-57 %), `tb04` 686.9M to
  364.2M (-47 %), `tb02` 660.6M to 440.5M (-33 %), `tb05` 143.1M to 101.9M
  (-29 %), `tb06` 78.3M to 63.6M (-19 %). In `tb03` the adder-tree lanes,
  whose copies joined two statements into one sibling group (T1-D19), form
  a group per statement: their evaluations double and the total rises by
  0.65 %. Alternating runs on one CPU against port-copy domains and folded
  member dependencies: `tb04` 1.51x (5/5 faster), `tb07` 1.37x (5/5),
  `tb02` 1.32x (5/5); over 10 rounds `tb05` 1.06x (7/10), `tb03` 1.05x
  (8/10), `tb06` 1.04x (7/10), and `tb19` 0.98x (3/10, its fastest runs
  equal) with 0.06 % fewer evaluations, within its spread. Peak RSS falls
  by up to 12 % (`tb19` unchanged). Every perf row generates the same
  model C.

### Clock domains

- **Trade-off:** every clocked process waited on its clock by itself, so at
  every edge each one paid a step of the row's subscriber walk, its wake
  (unlink from the waiter list and from the row, queue), a scheduler turn
  and the re-arm (`register_wait`: link, row lookup, subscription insert,
  snapshot); a testbench with 612 clocked processes on 4 clocks paid that
  612 times per edge. One generated function per clock domain (the
  study's R4) would remove the turns too, but a domain crosses instances,
  so it would undo the sharing of instance bodies, as it would for
  combinational clusters (above), and with operators that are calls on value
  descriptors the compiler could keep little in registers across members.
- **Decision:** the members keep their processes and generated bodies; what
  changes is who waits (`src/sim/execution/domains.rs`,
  `src/sim/rt/scheduler/domains.c`, decision T1-D16). Lowering marks the
  `always @(e) s` procedures whose event control lists signals with edges
  and whose turn changes nothing another process reads before the NBA region
  (blocking stores only into variables no other process reads or writes;
  prints, nonblocking assignments, calls of functions that store nothing
  outside themselves), and each member's one event control joins its
  domain at the first arm (`llg_domain_join_*` in place of the ordinary
  arm). At run time the
  members that arm one event list (storage, edges, order) share a carrier
  whose one wait stays registered (state byte, serial rule, dormant
  subscriptions); its turn runs every
  member it woke, in declaration order, each as a turn of its own (current
  process, zero-delay pass, the check that ends it, retirement). A turn
  resumes the member at its event control and ends at the end of its
  statement with `LLG_CO_SUSPEND_AT` of the control's resume point: one
  call of its body with no arm, status change or waiter (simb-clocked; the
  record keeps its random stream, name, step budget and `disable` target).
  Every rule is a compile-time fact per process
  and no domain is undone at run time; a domain of one member still saves
  its re-registration, so there is no threshold. Other processes run the
  ordinary arms, registration, spawn and wake unchanged, and the domain code
  is out of line (a turn's functions placed warm, the rest `LLG_OUTLYING`),
  so it does not move their functions; the carrier's wake
  takes a branch of `wake_proc_at` on a byte every wake reads (the record
  keeps its size: spare bytes hold the carrier's state and mark a member).
  Since combinational members became functions (simb-assign) the carrier
  keeps this protocol alone.
- **Evidence:** members per testbench and its clocked `always` loops:
  `tb21` 4,716 of 4,731, `tb22` 654 of 656, `tb28` 612 of 632,
  `tb26` 402 of 402, `tb19` 169 of 170, `tb16` 7 of 7; the loops
  left out use simulation control, random or file services, or statements
  outside the admitted set. Calls in one `tb28` run (gprof call
  counts): `register_wait` 2,732,709 before, 162,309 after; `wake_proc_at`
  3,091,806 and 538,814; `wait_source_find` 6,413,731 and 3,843,335; the
  carriers re-arm 16,800 times, and the members' 2,696,703 arms remain,
  each a call and a suspension. Against the base with value scopes only
  where an owner registers (alternating runs on separate physical cores,
  CPU seconds, load 6-8): `tb28` 5.19 -> 4.41 s (1.18x) and `tb19`
  13.19 -> 12.31 s (1.07x), 3 pairs each; before the final placement, `tb22`
  1.19x, `tb26` 1.07x and `tb21` 1.05x, and `tb16` 0.94x with
  its runs spread over 13.9 to 16.8 s (an A/A pass of identical
  executables gave it 0.91x). Outputs are identical on the six testbenches
  and the 18 perf rows. Rows with members (10 of 18; median of 5 batched
  samples): `many_processes` registers -13.0% and masked -12.3%,
  `rtl_datapath` narrow -6.9% and wide -4.2%, the others within the A/A
  spread (-5.4% to +6.1%). The first version tested every arm of an event
  list, every registration and every startup spawn for a member, and its
  code sat among the hot functions and moved them by 1.4 to 3.7 kB;
  `zero_delay_churn.sv` and `prio_mux.sv`, whose models have no member and
  did not change, ran up to 7% slower. With the member arms and the code
  out of line (11 alternating batched pairs on one CPU, load 6):
  `zero_delay_churn.sv` at ten times its size -0.8% (median; minimum
  +0.5%, the tip faster in 7 of 11) and +0.6% (-1.9%) built with
  `-falign-functions=64`; `prio_mux.sv` -2.7% (-3.5%, 10 of 11) built with
  `-falign-functions=64`, but +1.8% (+2.2%) as built by default and +2.1%
  (+3.3%) at ten times its size. Its hot functions are the base's
  instruction for instruction (but for one byte test written `testb $3`
  instead of `cmpb $0`), and five of them start 32 bytes away from their
  base place modulo 64, because the compiler inlines differently in a
  spawn function in front of them; aligned, the tip is faster, so the
  default build's difference is where the functions sit, not what they do.
  Peak RSS is within 260 kB on every row and testbench (`tb16` 0.09%).
  Every model's runtime grows by 5.3 KB of text (3.7 KB of code behind the
  model's other code, 0.5 KB in `.text` from different inlining) and 64
  bytes each of data and bss. Generation time was not measured separately.
- **Member turns as calls (simb-clocked):** a turn costs the resume, the
  body, the step check and the check that ends it. Profiles of `tb08`
  (SIGPROF): the member arms fall from 2.4% of the samples to none and the
  carrier's turn from 5.5% to 2.6%. Shadow updates (`llg_nba_shadow`, 9.8%
  of the samples of `tb08` and 11.5% of `tb21` with the element form)
  took their value by value: every call site copied the descriptor with
  16-byte loads of just-written 8-byte stores, which cannot be forwarded.
  Three forms were timed together with the base on normal builds (rounds
  of one run each on one CPU, a host loaded by unrelated jobs, medians):
  the compare in line with the value by value, the same with the value by
  pointer, and the call with the value by pointer. `tb08` ran 1.18x, 1.275x
  and 1.115x faster, a reduced workload of 1,024 registers that change at
  every edge 1.19x, 1.31x and 1.32x (36.6 to 28.0 ns per register turn with
  the form taken, against a target of 22 ns; the commit of the updates,
  `sig_write_at` and `sig_publish`, is now about half its time), and
  `tb21` 0.97x, 1.02x and 1.03x, where a second copy of the base
  binary ran 0.965x. The compare in line grows the bodies of `tb21` by
  12% (963 sites) without a measurable cost there once nothing is copied,
  so the in-line form by pointer is the one taken. Rows without a member or
  a shadow site compile to the same model code. Peak RSS is within 520 kB
  on every testbench and row.
- **Member entry hints (simb-turn):** profiles of the large testbenches put
  4-9% of all samples on the first instruction of member bodies, entered
  through the turn's indirect resume call, and 43% of the carrier's own
  samples in `tb08` right after the load of the member's name: each member's
  turn waited for its record, root frame and code. Members of a turn are a
  fixed list, so the turn requests the first line of the root frame (which
  also holds the chain's resume pointer) of the member two places ahead
  (`LLG_DOMAIN_PREFETCH_DISTANCE`, `LLG_DOMAIN_PREFETCH_FRAME_LINES` in
  `domains.c`; `LLG_PREFETCH` in `llg_compiler.h`), and the member list keeps
  each member's name, so the turn records it without reading the record.
  Against the base (CPU seconds, alternating runs from one path on one CPU,
  load 1.2-1.9, outputs identical, peak RSS within 260 kB): `tb21`
  1.044x (7 of 7), `tb12` 1.053x and `tb09` 1.063x (3 of 3),
  `tb22` 1.052x, `core` 1.057x and `tb08` 1.011x (2 of 2), a workload
  of 1,024 registers in one domain 1.019x (3 of 5); a second pass gave
  `tb08` 1.002x and the workload 1.014x, and with `-falign-functions=64`
  `tb08` 0.993x (minimum 1.000x) and the workload 1.021x. Forms measured
  the same way and left out: a hint at the next member's code (a data
  prefetch of its first line) cost `tb08` 3% (0.970x with it alone, 1.022x
  without it) and gained nothing on `tb21`; the record's name line
  instead of the list's copy cost the workload 4.6% (0.942x against the
  base); a second frame line gained about 1% more on `tb12`,
  `tb09` and `core` but cost `tb08` 1.2% against the same build
  with its hints disabled (0.979x against the base, aligned). `tb08` runs one
  domain of a few dozen members whose lines stay cached, so there every hint
  is instructions with nothing to gain; the default is the form without a
  measured loss. Perf rows: `many_processes` registers -1.3% (10 of 10;
  -0.6% aligned); the rows with no member, whose domain code never runs,
  moved with the placement of their functions (only cold functions changed
  size, about 1,960 moved): `prio_mux` +2.0%
  and +1.6% aligned, `scheduler` at ten times its size +1.1% and +0.7%,
  `wide_values` +0.9% and +0.3%, `scheduler` -0.9% and +0.7%.

### Clock domains through port copies

- **Trade-off:** an input port that keeps a variable of its own (decisions
  A21-D1, A21-D2: a source that starts at 0 rather than x, a type
  conversion such as a `bit` clock into a `logic` port, or any port of a
  design with assertions) gave each instance's clocked processes a list of
  their own, so one clock or reset made one domain per instance, and every
  edge paid each domain's carrier wake, turn and re-arm. Sharing the port's
  storage would show at time 0, the reason the copy stays; keying domains by
  the clock alone would need a second trigger per member for asynchronous
  edges.
- **Decision:** after the domains are found,
  [`execution/domains/copies.rs`](../src/sim/execution/domains/copies.rs)
  points each member's list at the first copy of a class of port links that
  compute the same value from one source (or from the copies of one class)
  at one rank outside every loop, the only writers of copies that start at
  their default; the copies change together in every settle, so the members
  wake in the same time step on the same edges (decision T1-D16). The first
  instance of a class no longer shares its member body with the others (its
  list names its own copy, theirs name it): one more body per class. The
  links still run in every settle, also where no member reads its own copy
  any more.
- **Evidence:** quick-built llg, release models, 5 alternating rounds on one
  CPU each (load 14-16): a 4,096-register ring with an asynchronous reset
  that starts at 0 and constant data 21.2 s to 0.244 s (86.9x; the
  reference 0.17 s); the same ring enabled in one cycle of 16 51.2 s to
  12.2 s (4.2x; 33-36 s to 6-7 s on a quiet lane; the reference 2.53 s: the
  rest is the 4,096 evaluations per cycle of the enables, below). None of
  the 38 design testbenches has such a class (their models without
  optimization are unchanged); the assertion row has one (the clock copies
  of its 32 lanes, kept by the time-0 rule for designs with assertions): at
  100 times its cycles +6.2% median, 3 of 10 wins, minimum -1.6%, its time
  being the assertion engine's (ambiguous under load).

### Member dependencies after folding

- **Trade-off:** a member's dependency list comes from its source, so a
  conditional on a parameter (`(DIV == 1) ? 1'b1 : (phase % DIV == 0)`)
  kept the operands of the branch the optimizer removes, and every change
  of them evaluated the member again for a value that cannot change: 4,096
  evaluations per cycle in a ring with such enables. Taking the list from
  the optimized operations costs one walk of each member after the passes.
- **Decision:**
  [`execution/member_dependencies.rs`](../src/sim/execution/member_dependencies.rs),
  run by `opt::run` after the last effect refresh, drops from the list of a
  member that evaluates first (continuous driver, `always_comb`,
  `always_latch`) what its pure evaluation no longer reads, when the
  evaluation carries nothing from one evaluation to the next (decision
  T1-D15). An `always @*` procedure keeps its list: its first evaluation
  follows a change of any dependency. Without optimization nothing folds and
  the lists stay.
- **Evidence:** same setup: the ring with constant enables and a synchronous
  reset 0.850 s to 0.234 s (3.6x); with four levels of continuous
  assignments between registers (5,000 cycles) 18.98 s to 8.70 s (2.2x,
  with the untaken-branch fix of the time-0 observer rule that let its clock
  port collapse; the reference 2.30 s). Eight of the 38 testbenches drop a
  few dependencies (tb21: 2 of 1,093; tb02: 11 of 2,865, 4 members left
  with none), the same outputs; medians over 5 or 10 alternating rounds
  under load 6-19: tb09 -8.9%, tb05 -1.6%, tb21 -1.2%, tb04 -0.9%, tb06
  -0.4%, tb07 +0.7%, tb02 +2.7% (3 of 10 wins), tb12 +3.5% (2 of 10; a
  profile pair shows the same mechanism shares within sampling noise, so
  placement in the LTO build is the likely cause).

### Idle member turns

- **Trade-off:** on the idle-heavy testbenches most clock domain member turns
  change nothing: the member's inputs did not change since a turn that
  issued no update, so the turn computes the same values again (a census of
  `tb01`, `tb06`, `tb08` and eight more found 77-90% such turns on eight of
  them). Skipping such a turn needs to know that nothing it reads changed,
  which costs a mark per change of its inputs; a member that is rarely idle
  would pay the marks for nothing, and a write path that does not mark makes
  a skip wrong.
- **Decision:** an optimization option, on by default and off under
  `--no-opt` (`simulator.skip_idle`, `--[no-]skip-idle`; a generation-time
  choice, so off gives the same model as before). A static rule
  (`src/sim/execution/domain_skip.rs`) admits only members whose statement and
  called functions read nothing but storage, array cells, locals and
  constants, do nothing a skipped turn would drop (time, sampled values,
  random streams, prints, assertions, coverage, `unique`/`priority`
  checks...), store only into targets no other process assigns, and read
  only storage whose every writer is an assignment the storage walk reports,
  or net alias views (a port bound to a constant select, a concatenation of
  nets or an inout's bits), watched at their visible cells, which the runtime
  rewrites through the publishing path at every change of their nets (net
  writes, driver commits, delayed nets, force and release, of the nets or of
  the view); a model with VPI, DPI exports, switch networks, randomization, SDF or
  checker free variables admits none. The member's read set (signals whole
  or over constant bit ranges; an array through its contents marker when the
  array keeps one anyway or only `initial` procedures store it, else cell by
  cell for dense arrays of at most `WATCHED_CELLS` = 64 cells, or only the
  constant cells it reads (see "Constant cells of several writers"); nothing
  that no writer stores into, nor what the member alone stores into) is named
  at its join. The runtime (`domains.c`, "Skipping idle turns") puts a domain reader
  on each storage's combinational fanout, or on a fanout of its own, so every
  path that marks combinational readers also sets the member's run flag; a
  subscribed member with a clear flag whose last turn held no shadow and
  queued no update skips, touching one state byte. The readers stand beside
  the fanouts and a fanout carries one flag bit, because a combinational
  fanout grown from 48 to 64 bytes cost a narrow-register row 1-2% with the
  option off; a fanout of its own takes a row only while one of its readers
  is subscribed, so storage only parked members read keeps its plain stores. The marking walks test that bit
  once at entry and mark through an out-of-line copy when it is set, the skip state stands at the end of the
  runtime state, a domain none of whose members probes or is subscribed takes the plain turn, and a member's
  read set is named at the end of its body (a jump before the join and back), so that with the option off, and
  for members that never idle, the walks, the runtime layout and a shared body's record are as without the
  option: each of these cost a narrow-register row 1-3 %. Adaptive subscription:
  members probe `LLG_DOMAIN_SKIP_PROBE` (32) turns, subscribe when at least
  one turn in `LLG_DOMAIN_SKIP_MIN_PARTS` (4) was idle, park when a window
  skips less, and parked members probe again every `LLG_DOMAIN_SKIP_RETRY`
  (1024) domain turns. `LLG_CO_DEBUG` runs every turn it would skip and
  aborts if it changes anything.
- **Evidence:** release models over dev, one CPU, 5 alternating rounds on a
  quiet machine: tb06 1.53x (paired 1.56x), tb08 1.49x, tb01 1.54x, tb19
  1.03x; peak RSS +5.4% on tb06 (the read sets of 2487 members at the end of
  the run: wait-source rows of own fanouts, own fanouts, readers and side
  arrays; the build's entries are freed before), unchanged on the others. Outputs are the same with the
  option on and off, and with every skipped turn rerun under `LLG_CO_DEBUG`,
  on the 38 design testbenches; with it off the fixture corpus generates the
  same models as before, and the 94 fixtures with skip sites give the same
  outputs and waveforms on and off. The members of the narrow and wide
  register rows and the assertion row never idle and park after their probe;
  rows stay within noise of the model before the option, the narrow row
  within 0-3% over 45 interleaved rounds.
- **Evidence (net alias views):** on tb06, 175 of the 310 member turns per
  cycle that ran without a read set read only views besides watchable
  storage; watching the views' visible cells cut the member turns run from
  105.8M to 74.8M (without a read set 60.3M to 26.3M). Release models over
  dev, one CPU per testbench, 5 alternating rounds: tb06 1.09x (paired
  1.09x), tb02 1.07x (paired 1.08x), tb05 1.10x (paired 1.04x), tb19 1.04x;
  peak RSS +0.8% (tb06, tb02) and +1.7% (tb05). Arrays of more than
  `WATCHED_CELLS` cells stay out: watching the 45 tb06 members that read
  them cell by cell would save another 6.4M turns but grow the read sets
  from 21K to 56K entries and the own fanouts from 9K to 44K.

### Narrow expressions evaluated natively

- **Trade-off:** every packed operation was one out-of-line runtime call on
  value descriptors, whatever the operand widths: the call, the descriptor
  loads and stores, a width dispatch at run time, a temporary per operator
  node and a constant built before each use. Value operations were 15% to
  37% of the instructions of the design testbenches. Evaluating an
  expression as C on machine words costs generated code (the exact calls must
  stay for operands with X or Z) and C compile time.
- **Decision:** a maximal subtree of pure operators whose operands and results
  are at most 64 bits is rendered twice behind one test
  (`src/sim/emit_c/owned/narrow.rs`, `src/sim/rt/value/narrow.h`). When a
  leaf has an X or Z bit, when a leaf's descriptor is not of the width and
  sign the tree was planned with, or when a run-time select index is out of
  range, the exact four-state calls run, the same statements as before;
  otherwise one C expression on the leaves' value words computes the result,
  which is stored once. The test is made at every evaluation; there is no
  model-wide mode. The exact routines stay the definition of each operator
  and the only code for unknown operands, wide operands and the operators
  outside the list (power, signed or variable division, ascending or
  out-of-range part selects, `inside`, patterns, streams, aggregate
  conditionals, system functions). A condition takes its truth from the
  native expression without building a value, and the conversion of an
  assignment to a whole target (cast, two-state) is part of its tree. A
  constant of at most 64 bits is never built by a call: outside generate
  iterations a borrowed one is a static literal of the model, and a known one
  that needs a temporary is stored into it inline. The native expression is
  made of macros that use each operand once, not of inline functions:
  nothing is declared, so frames, overlays and the stack bound of an
  unoptimized build are unchanged (128 statements of nested inline helpers
  grew a Clang `-O0` frame from 72 to 4,136 bytes; macros keep it at 40). A
  tree is bounded by named constants: `NARROW_TREE_MAX_NODES` (96 operators)
  and `NARROW_TREE_MAX_PARENS` (60 nested parentheses; C11 5.2.4.1
  guarantees 63, and a 96-operand sum exceeded Clang's 256); an operand past
  a bound is evaluated as a tree of its own. No per-target tunable: the
  planes are 64-bit words on every target. One test per tree rather than per
  operator: one predictable branch per expression, no unknown-plane data
  flow in the native path, and four-state results that cannot change because
  the exact branch is the code that ran before. Instance records: a payload
  a shared body spells in both renderings is one record field (fields equal
  in every member of a class are merged), and in generate iterations a
  one-limb constant stays such a payload instead of a model constant, which
  would cost each instance a descriptor and a relocated pointer.
- **Evidence:** wall time is the median of three alternating base and tip
  runs of each design testbench, one physical core each, and of five batched
  samples of each perf row on one CPU; every output is unchanged. Seven
  design testbenches run 1.13 to 1.53 times as fast, median 1.35
  (`tb15` 1.53, `tb16`, `tb17` 1.37, `tb19` 1.35,
  `tb26` 1.24, `tb22` 1.17, `tb28` 1.13). Perf rows:
  `prio_mux.sv` 15.2% less wall time, `mul65.sv` 15.9%, `containers.sv`
  14.5%, `scheduler.sv` 14.1%, `rtl_datapath.sv` 13.7% (narrow) and 4.9%
  (wide), `assertions.sv` 7.2%, the 2,000-process corpus rows 9.0% and 4.0%;
  the rows of 2.6 to 7.8 ms change by -3.9% to +0.4%, inside their spreads.
  The model C of the seven testbenches grows by -0.2% to 6.0% in lines (1.0%
  to 8.3% in bytes; 90 to 2,303 trees each), their executables' text shrinks
  by up to 1.1%, and two runs each of the C build of `tb26` and
  `tb28` took 4% and 5% longer. Peak RSS of every row stays within the
  256 kB steps of its samples, and the images of the two many-process rows
  are 1.9% and 1.1% smaller (record fields merged, no model constants in
  generate bodies).

### Narrow owners and descriptor store widths

- **Trade-off:** after narrow expressions became native, a value of at most
  64 bits still cost more than its operations. Its descriptor was written as
  two 8-byte words, a 4-byte width and a 1-byte sign, and read back with
  16-byte copies and 8-byte loads: a load spanning several younger stores
  waits for them to retire instead of being forwarded. Every temporary was
  destroyed (a test and three stores), an element read for one consumer was
  copied into a temporary first, a local's initializer was built in a
  temporary, converted, moved and destroyed, and a two-state local was tested
  for unknown bits it cannot hold. Any change must keep every value, X and Z
  included, and the descriptor ABI.
- **Decision:** on the compact descriptor every writer of a narrow value
  stores the words as one 16-byte unit and width plus sign as one 8-byte unit
  (`llg_gmp_sv4_put`, `LLG_STORE_WORDS` in `llg_compiler.h`), and the hot
  readers load each word on its own; the emitter drops the destroys of narrow
  temporaries, borrows whole element reads and indices in place
  (`Frame::borrowed_cell`), stores a known initializer or a default with one
  in-line store, and reads declared two-state locals in proven frame cells
  without their unknown test ([storage](../src/sim/emit_c/storage.md#narrow-owners),
  [facade](../src/sim/rt/value/facade.md)). Each is a static fact of one site
  (planned width, backend, cell proof); the legacy descriptor and models with
  the VPI catalog keep the forms that need them. The alternative of keeping
  replace and the move copy on the
  old field stores (only `llg_nv_put` and the zeroing through the helper)
  measured within noise of this one (`tb16` 1.016x, `tb18` 1.010x,
  `tb15` 0.988x, `tb21` ambiguous) and leaves the destination forms'
  stores split, so every writer uses the helper.
- **Evidence:** CPU time of alternating base and tip runs of the same
  executables from one fixed path on one CPU; outputs identical on every
  timed testbench at every step. The host carried other projects' load (load
  average 5 to 22) throughout, so single pairs moved by up to 10%. All steps
  against the base: `tb28` 1.256 (3/3), `core` 1.253 (2/2),
  `tb08` 1.220 (2/2), `tb15` 1.136 (3/3), `tb12` 1.132 (2/2),
  `tb22` 1.117 (3/3), `tb16` 1.114 (3/3), `tb18` 1.053 (3/3),
  `tb19` 1.051 (3/3), `tb21` 1.041 (3/3, minimum-sample ratio
  1.122). Step by step (median against the step before): store widths
  `tb08` 1.082, `tb12` 1.084, `core` 1.053; dropped destroys
  `tb28` 1.134, `tb12` 1.077, `tb21` 1.064, `tb18`
  1.044; borrowed elements and indices `tb08` 1.041, `core` 1.033;
  one-store initializers `core` 1.076, `tb18` 1.035; two-state
  locals `core` 1.048, `tb18` 1.040. Executable text shrinks by 4%
  to 18% (`core` 6.71 to 5.50 MB, `tb21` 4.60 to 4.12 MB,
  `tb12` 4.05 to 3.56 MB) and peak RSS is unchanged or up to 1.3 MB
  lower. Perf rows (median of 10 batched rounds, CPU time): `scheduler.sv`
  8.2% less (8.5% in the ten-times row), `containers.sv` 6.7%,
  `rtl_datapath.sv` 2.8% (narrow) and 3.4% (wide), `testbench_tasks.sv` 2.8%,
  each faster in 10 of 10 rounds but `scheduler_x10` (8 of 10); the rows of
  1.4 to 6 ms move by -2.5% to +1.8% inside their spreads. Built with
  `-falign-functions=64` on both sides they move by -4.6% to +1.3%, and the
  rows slower there (`cpu.sv` +1.2%, `fifo.sv` +1.3%) are faster in the plain
  build, and the reverse (`comb.sv`, `uart.sv`): code position, not work.

### Queue front pops without moving the elements

- **Trade-off:** a packed queue kept its elements at the start of its block,
  so `pop_front` moved every remaining element and identity down one slot:
  a queue used as a FIFO of n elements cost O(n) per pop. In `tb14`
  78% of the samples were in `llg_queue_pop_front_into`. A gap before the
  elements makes the pop O(1) but leaves slots unused until they are taken
  back.
- **Decision:** a front pop moves `data` and `element_ids` on and counts the
  slot in `head` (`src/sim/rt/container/queues.c`); every reader keeps
  indexing `data[0..size)`. When the queue needs room at its end, the
  elements move back to the start of the block; a gap at least as long as
  the elements has paid for that move with its pops, and a shorter one would
  soon be taken back again, so the block then also grows by doubling as
  without a gap (unless it is at the queue's bound). `delete()` takes the gap
  back at once. A queue never pops from the front costs nothing new; the
  descriptor is 8 bytes larger. Queues of strings, class handles, unpacked
  structs and other non-packed elements (`llg_queue_value_array_t`,
  `src/sim/rt/container/queue_values.c`) keep the same gap: their front pop
  moves `data` on and zeroes the vacated slot. Both kinds decide when to keep
  or grow the block through the same two helpers
  (`llg_queue_gap_keeps_block`, `llg_queue_grown_capacity` in
  `src/sim/rt/llg_container_prelude.c`).
- **Evidence:** one run of `tb14` (generation, C build and run) took
  26.5 s of CPU instead of 91.6 s, with the same output; the final pass of
  the simb-hybrid task is recorded with the task's other changes.
  Value queues: a FIFO of 4,096 strings and 4,096 unpacked structs cycled
  400,000 times took 0.27 s of CPU instead of 1.54 s (two runs each, same
  output).

### Constant case items picked by value

- **Trade-off:** a case statement compared its selector with each item value
  in order, one four-state compare call per value, building each constant
  first: a lookup table written as a case of n constants cost O(n) calls per
  evaluation. In `tb08` 25.5% of the samples were in `sv4_case_eq_to`, from
  two 64-entry ROM functions its clocked processes call. Picking the item by
  value costs a second form of the statement in the generated code.
- **Decision:** a `case`, `casez` or `casex` statement whose item values are
  all constants of its selector's width (1 to 64 bits) without X or Z bits
  picks its item through a C `switch` on the selector's value word when the
  selector has no X or Z bit and the shape its leaf was planned with
  (`case_dispatch` in `src/sim/emit_c/owned/statements.rs`); otherwise the
  compares of the general form run, in item order. With known item values a
  wildcard bit can only be an X or Z bit of the selector, so a known selector
  matches exactly the items equal to it; the first item that names a value
  takes its label. Each item's statements are emitted once, behind a label
  that a second `switch` on the picked item jumps to, outside every C `switch`
  (which would capture a `break` of an enclosing loop or a coroutine's resume
  label in them), and in item order, the default's included: the order in
  which the execution analysis numbers their suspension sites, which the frame
  takes as it emits them. Items with X or Z bits, wider selectors,
  `case inside`, reals and computed item values keep the general form.
  `unique`, `unique0` and `priority` cases take the same switch: each label
  also carries the number of distinct items naming its value, which a
  `unique` or `unique0` case counts as its matches (12.5.3), so the
  violation checks stay exact without the compares. On an X or Z selector a
  `unique` or `unique0` case compares every item to count its matches, and a
  `priority` case stops at the first, as before. A `unique case` ROM of 64
  constants called 3,000,000 times took 0.21 s of CPU instead of 2.94 s
  (two runs each, same output).
- **Evidence:** one pair of `tb08` runs (CPU, fixed path) took 147.9 s
  instead of 382.0 s against the task's base (with the frame cells and queue
  changes above it, which touch three locals and no queue of `tb08`), with
  the same output and peak RSS; `tb28` ran 1.11 times as fast and
  `tb19` 1.02 times (medians of three pairs against the queue change, in
  a host spread of up to 14%). The model C of `tb08` has 12 dispatches and
  0.6% fewer lines.

### Large models as parallel translation units

- **Trade-off:** the C compiler optimizes one translation unit on one CPU,
  in time that grows faster than the unit, so a large `model.c` took minutes
  on an idle machine. Several units build in parallel, but a call between
  units is not inlined, every unit parses the shared header, and a symbol
  used across units needs external (hidden) linkage.
- **Decision:** after rendering, a model whose function text exceeds
  `DEFAULT_UNIT_BYTES` (512 KiB, `LLG_MODEL_UNIT_BYTES`) is cut into
  `model.h` and at most `MAX_UNITS` (32) units (`emit_c/units.rs`). A
  function only one other function calls, up to `AFFINITY_BYTES` (16 KiB),
  stays with its caller so the compiler can still inline it; an object
  only one function names moves with it and stays `static`; constant data
  and `static inline` helpers naming only such data are copied into the
  header so every unit folds them; the rest is balanced largest first.
  The other objects are the model's data: after the functions they fill
  the units in order up to an even share, so each unit holds a consecutive
  run and the units link in source order (see the data evidence below).
  Cross-unit symbols are `LLG_INTERNAL`, so on ELF they stay out of the
  dynamic symbol table and calls stay direct. Subroutines no call reaches
  are `LLG_MAYBE_UNUSED` instead of being named in `llg_model_start`, which
  would export each one and keep an out-of-line copy. Smaller models stay
  one `model.c`, unchanged. The run-once startup functions that a split
  cannot shorten became tables: consecutive packed unpacked arrays start
  and tear down in one loop over `llg_array_storage_t` rows, and
  consecutive plain X, Z or zero fills run over `llg_array_fill_t` rows
  (`initialization.rs`). Both keep model order: grouping the arrays by
  element representation reordered the runtime allocations of their
  dependency bindings, which every later write walks, and made `tb22` 2.9%
  and `tb17` 1.9% slower with no change to any code they run.
- **Evidence:** release `llg`, C build given 14 CPUs, ccache off, two
  rounds against dev, every output unchanged. The C build of the user's
  testbenches took 10.6 s instead of 164 s (`tb21`, 23 units), 4.5 s
  instead of 56 s (`tb10`, 14), 6.8 s instead of 40 to 46 s
  (`tb19`, 7), 4.3 to 4.6 s instead of 32 to 35 s (`tb22`, `tb11`,
  8), 3.5 to 3.7 s instead of 15 to 21 s (`tb17`, `tb28`, 5)
  and 3.0 to 3.4 s instead of 5.5 to 6.7 s (`tb08`, `tb26`, 2); the
  compiler's peak RSS fell from 2.0 GB to 228 MB (`tb21`). Generation
  is unchanged apart from the cut itself (at most 0.6 s), so `tb21`
  builds end to end in 23 s instead of 176 s and `tb10` in 32 s
  instead of 87 s. Total C CPU fell too (`tb21` 164 to 81 s,
  `tb10` 56 to 48 s, five others 5 to 16% less; `tb08` 2% more),
  except on `many-registers-100k`, whose 31 MB are data: spread over three
  units it builds in 5.4 to 6.1 s instead of 6.9 to 8.0 s, for 11 to 13 s
  of CPU instead of 7 to 8 (each unit declares the objects its tables
  name); `sites-4100`, `tasks-128` and `many-registers-10k` and `-20k`
  stay one `model.c`. Against keeping that data in `model.c` (31.6 MB,
  7.7 s), the spread changed the testbenches' LTO builds by -1.0 to
  +0.6 s (means of three rounds; `tb19`'s builds vary from 6.8 to
  10 s with either cut) and took up to 10% more CPU (`tb19`,
  `tb10`: 77,560 cross-unit declarations instead of 6,973); the cut
  itself takes 0.7 to 0.9 s on `many-registers-100k` instead of 0.6 s.
  Simulation against the old cut, pooled pairs of two batches: -0.1 to
  +0.6% per testbench, with batches disagreeing in sign (`tb19` +1.4%
  then -1.4%); the data keeps its order but a few blocks move (shadows
  after alias tables) and 30% of function neighbours change. Against dev,
  `tb22` runs 0.7% slower (3 of 19 pairs faster), the others -8.2 to
  +0.5%.
  The tables alone (one unit) take `tb21` to 90 s and `tb10`
  to 47 s; against one unit the cut costs 0 to 16% more CPU. Units of
  256 KiB saved at most 0.8 s more at 4 to 43% more CPU and slowed
  `tb10`; 1 MiB units made four of five builds 59 to 85% longer.
  Simulation, medians of three fixed-path pairs: `tb22` 0.7% faster,
  `tb26`, `tb17` and `tb28` 0.2 to 1.2% slower in runs
  that overlap, `tb21` 7.4% faster within a 21.6 to 28.5 s spread
  (its profile is unchanged); one pair: `tb10` 3.5% and `tb11` 1.2%
  faster. `tb19` ran 3.0% slower by medians, though its fastest run is
  the tip's; one unit against the cut was 1.6% faster (one tip run in
  three faster), and its profile shows why a cut can cost: the constant
  and partial-inlining clones GCC made of SystemVerilog functions called
  from processes in other units are gone; link-time optimization brings
  them back (next section). Fourteen of the 18 perf rows
  build byte-identical executables; of the other four, `v_scheduler` and
  `v_assertions` run 1.9% and 0.6% faster, `d_gen16` and `d_gen64` 3.5%
  and 0.9% slower, and at ten times their size 7.0% faster and 0.1%
  slower; peak RSS stays within the 256 kB steps of its samples.

### Link-time optimization of split models

- **Trade-off:** units cost the cross-unit inlining and the constant and
  partial-inlining clones GCC made of functions called from other units
  (`tb19`: 332 IPA clones against 360 in one unit, its `epat` and `kvpat`
  clones gone). Link-time optimization brings them back but moves code
  generation into the link: more CPU, a larger link, and a toolchain with its
  LTO tools. GCC's partitioner also places the model's objects partition by
  partition (`tb22`: 2,026 of 4,725 adjacent global pairs kept, against 4,556
  for the split), and that layout alone made `tb22` 4.5 to 12.5% slower in
  three batches: its runtime hot spots (`sig_write_as`, `llg_nba_shadow`,
  `domain_turn`) took more samples with identical code.
- **Decision:** on by default (`ModelLto`, `--[no-]model-lto`,
  `build.model_lto`; `MODEL_LTO_CMAKE` in `src/sim/build.rs`). Only a split
  model links with it; every model's configure still runs the toolchain check,
  so whether a build fails never depends on the design's size, and a missing
  tool stops the build with its name and the off switches instead of falling
  back. Every object a unit defines is `LLG_ORDERED` (GCC's `no_reorder`):
  the objects keep source order and the partitions stay parallel, where
  `-fno-toplevel-reorder` makes one partition (the single-unit build time:
  `tb22` 33 s, `tb21` 89 s) and `-flto-partition=1to1` still reorders.
  GCC links with `-flto=<jobs>`: `-flto=auto` ignores the affinity mask and
  ran 26-32 LTRANS processes under a 14-CPU mask (link tree peak 1.5-1.7 GB
  against 0.7-0.9 GB). Toolchain details: [cross-platform](cross_platform.md#generated-models).
- **Evidence:** release `llg`, GCC 14.2 `-O3`, C build given 14 CPUs, ccache
  off, two rounds against dev (one unit), every output identical. C build
  wall: `tb21` 12.4 to 12.9 s (dev 158 to 162 s), `tb10` 9.4 to
  10.3 s (49), `tb19` 7.5 to 7.7 s (38 to 39), `tb22` and `tb11` 4.7
  to 5.3 s (33 to 35), `tb17` and `tb28` 3.0 to 3.5 s (14 to
  19), `tb08` and `tb26` 1.5 to 2.4 s (5.5 to 6.2). Against the split
  without LTO that is up to 5 s more on `tb10` and 2 s on
  `tb21`, and 0.5 to 1.5 s less on the four smallest models, which
  get more LTRANS partitions than units; CPU is 7 to 32% above dev's (40%
  below on `tb21`). The compiler's peak RSS is 94 to 263 MB (dev up
  to 2.0 GB); the link's processes peak at 0.4 to 1.7 GB together.
  Configure takes 0.3 s instead of 0.18 s (the check; CMake keeps no
  result). The cost: `many-registers-100k`, 31 MB of data (200,000
  process-local registers, their NBA shadows and the tables naming them)
  beside 4 kB of functions, builds in 21.5 to 21.8 s instead of 6.9 to
  7.5 s. Its data spreads over three units compiled in at most 6.3 s, but
  the link runs 7 s of serial WPA and one LTRANS partition of 4.4 s (GCC
  partitions by code); without `LLG_ORDERED` it takes as long (21.3 s).
  LTO stays on for such a model all the same: no size threshold switches
  it off, and `--no-model-lto` builds it in 5.4 s.
  Simulation, fixed-path pairs pooled over three or four batches at host
  loads of 3 to 9 (per-pair median change, tip faster): `tb19` -1.0%
  (14 of 19 pairs; the split alone was 3.0% slower), `tb22` +0.3% (6 of 26,
  8 more within 0.1%; median run -0.4%), `tb26` -0.3% (9 of 17),
  `tb21` -2.8% (5 of 8); three pairs: `tb28` -2.3%,
  `tb17` -1.8% and `tb08` -1.2% (3 of 3), `tb11` -2.6% and
  `tb10` -8.6% (2 of 3, runs spread over 53 to 70 s). LTO restores
  the clones (`tb19`: 358, dev 360, split 332). Of the 18 perf rows, 14
  build byte-identical executables; `v_assertions`, the one split row, runs
  0.9% faster, and the three single-unit rows changed by the branch's
  earlier commits run -0.4% (`v_scheduler`), +4.0% and +6.2% (`d_gen16`,
  `d_gen64`, runs of 1.5 ms whose change is startup tables; -0.1% and
  -2.0% in the previous pass). One unit with LTO (the 17 other rows)
  built 0.06 to 0.51 s slower in one partition and ran -4.4 to +5.7%
  against the same model without, within the 3 to 18% spread of its
  samples: no gain to pay for, so a single unit links as before.

### Cheaper stores and publications

- **Trade-off:** after the scheduling work the runtime's store and
  publication functions led the profiles: in `tb08` 95.5% of 4.7 G committed
  nonblocking writes left their variable as it was, yet each update linked
  its shadow, and the commit copied it and found it unchanged (22.6% of the
  samples); in `tb10` a member's plain store loaded the wait-source
  row to decide that it was plain (`llg_comb_store` 10.6%); and row lookups,
  38 to 86% of them misses, walked chained nodes of other storage
  (`wait_source_find` 6.0% of `tb10`, 10.3% of `tb21`). Each
  cheaper path must leave every wake, its order and every value-change
  callback as they are.
- **Decision:** five runtime changes, no generated-code change
  (`src/sim/rt/scheduler/`):
  - A shadowed nonblocking update that leaves its target as it is holds
    nothing (`nonblocking.c`): no other process writes a shadow's target, so
    the commit would find it unchanged, which is no update event (IEEE
    1800-2009 4.3). The shadow kept the sequence number of the batch's
    first update, and a later update of the batch that changed the target
    joined a late list at that number, so wakes kept their order; that
    bookkeeping was later replaced by a changing update's own position
    (unchanged updates take no place, below).
  - A member's plain-store test reads its subscription's back-link
    (`combinational.c`): every other subscriber of a row stands in front of
    the members' subscription, so it is alone exactly when the back-link is
    the row's head; the row itself is not loaded.
  - Marking keeps the member states in a byte array and the rank-queue links
    in an array of their own, and a store of at most 64 bits computes its
    changed bits once instead of per reader.
  - The wait-source index is open addressing with linear probing, the key
    beside each row pointer, at most half full, with backward-shift deletion
    (`wait_queues.c`): a miss reads index entries only, and rows lose their
    hash links. It takes 32 to 64 bytes per row against the chained index's
    11 to 21 plus a link of 8 in the row. A 4-byte hash tag beside the row
    (12-byte slots) was measured: at three quarters load it saved 0.5 MB of
    peak RSS on `tb21` but made `scheduler.sv` 5% slower (longer probe
    sequences); at half load it saved 0.15 MB and was about 2% slower than
    the key form there. It was not kept.
  - Dependency bindings are indexed by storage with the key beside each
    entry (`dependency_key_head` in `dependencies.c`), so a write of storage
    without bindings, the common case, is answered from the index instead of
    walking other storage's bindings in its bucket. The growth points and
    the relink rule are the bucket index's, so bindings are walked, and
    markers toggled, in the same order. The index takes 32 to 64 bytes per
    binding against the buckets' 8 to 16; the designs measured have two
    bindings per storage, so it is at most a quarter full (4 MB for 74,146
    bindings in `tb21`). A table sized by storages instead (relinked at
    the same binding counts, grown between them by moving entries) was
    measured and not kept: at most half or three quarters full it saved 2.3
    or 3.3 MB on `tb21` and ran it 1.21 times as fast, but `tb10`,
    whose table then went from a fifth to two fifths full, ran slower in four
    of five pairs (medians 0.88 to 0.98), and at three quarters
    `scheduler.sv` at ten times its size ran 4% slower.
- **Evidence:** CPU time of alternating base and tip runs of the same
  testbench executables, pinned to one CPU from one fixed path; medians of
  three pairs (one for `tb10` and `tb11`); outputs identical.
  `tb22` runs 1.13 times as fast, `tb08` 1.11 (113.1 s to 101.7 s),
  `tb28` 1.11, `tb11` 1.11, `tb21` 1.09, `tb17` 1.06,
  `tb10` 1.05, `tb26` 1.04 and `tb19` 0.99 (its runs
  overlap). Shares of the profiles: `tb08`'s nonblocking cluster fell from
  22.6% to 12.4% of the samples, `tb10`'s `llg_comb_store` from 10.6%
  to 6.5%, `wait_source_find` from 10.3% to 7.9% on `tb21`. Against
  the other four changes alone, the binding index makes `tb21` 1.12
  times as fast (1.08 in a second session) and `scheduler.sv` at ten times
  its size about 5% faster. Peak RSS rises with the two indexes: `tb21`
  by 8.8% (3.8 MB, 2.8 MB of it the binding index), `tb28` 7.6%,
  `tb11` 6.2%, `tb22` 5.9%, `tb17` 3.8%, `tb26` 2.8%,
  `tb19` 2.6%, `tb10` 2.3%; `tb08` is unchanged. Of the 18 perf
  rows (5 batched pairs), seven run 0.7% to 2.7% slower in the host's spread
  of 2 to 14%; at ten times their size or with 64-byte function alignment
  `rtl_datapath.sv` (wide) stays 0.4% to 0.9% slower, which fits the width
  test of the narrow mark path on wide stores, and the others do not
  repeat. Peak RSS of the rows moves by at most two 256 KiB steps, both ways.

### Array cells without change markers

- **Trade-off:** each cell of a scalarized unpacked array had a 1-bit
  element marker, the array a contents marker, and startup bound every cell
  to both. A reader of `xs[4]` at a constant index waited on the element
  marker, so every cell write probed the binding index (`dependency_slot`)
  and routed both markers through `change_route_markers` to a record or a
  toggle each, which the check then published: `tb21` has 3,050 such
  arrays (37,073 cells), and the two functions took 25% of its samples. A
  wait on a cell must still wake on each change of the cell, a reader with
  a run-time index on a change of any cell, and force, VPI callbacks and
  puts, sampled cells, `$monitor` and waves must keep seeing every change,
  with every wake in its old order.
- **Decision:**
  - A dependency on a cell at a constant index names the cell storage, as
    the descriptor form already did: event controls, `wait`, members, force
    sources, `$monitor` reads, packed ranges of a cell and virtual-interface
    cell waits (the slot's `cells` field is now the dense cells). No array
    has element markers.
  - An array keeps its contents marker, and its cells their bindings to it,
    only when something reads it as a whole: an `IrDependency::ArrayContents`
    (a run-time index, a whole-array read) or a virtual-interface storage
    slot (`IrArray::contents_marker`, decided on the optimized model by
    `codegen/lowering/array_markers.rs`). Every rendering of a marker goes
    through `emit_c::model::contents_marker`, which fails for an array
    without one.
  - The waiters of those cells keep their place in a check: after the
    waiters of other storage, where the second settle pass woke the element
    markers' waiters. The model lists every dense array whose cells a
    dependency names (`IrArray::cell_waits`) in one table, the runtime keeps
    their address ranges (`llg_cells_settle_late`), and a new row of such a
    cell is marked `late` (an envelope test, and a binary search inside it,
    once per row). The check settles a late record in two parts: in the
    first pass what the cell's own record ran before (clocking history,
    clock consumers, its markers, VPI value-change callbacks), in the second,
    in opening order among the marker records, its waiters and force
    expressions. Waking the waiters in write order instead measured 2% faster
    on `tb21` (inside the spread of its runs) and is what a trusted
    commercial simulator does for blocking writes, but that simulator wakes
    cells written by nonblocking assignments after variables, as llg does,
    and write order changes printed orders.
  - The binding index, whose remaining bindings are the cells of marked
    arrays, has a filter beside it: one bit per hash of each bound storage,
    4 bits per index entry (at least 8 per bound storage, a 32nd of the
    index's memory; now `LLG_ADDRESS_FILTER_BITS`, see
    [writes without row lookups](#writes-without-row-lookups)), tested inline
    with one multiply; only a set bit probes the index out of line. Bindings, their
    walk order and every consumer of the index are unchanged.
  - Not taken: a write site that passes the marker it knows. The emitter
    knows the array at its own cell stores, but VPI puts, force and release,
    `$readmem`, DPI and stores through a `ref` formal reach cells without
    it, so the bindings would have had to stay for them, a second path
    beside them.
- **Evidence:** CPU time of alternating base and tip runs of the same
  testbench executables on one CPU of an otherwise idle core set; outputs
  identical; three pairs for `tb21` and the `family B` and `family D` designs,
  one for the others. `tb21` runs 2.07 times as fast (13.73 s to
  6.64 s), `tb12` 1.58, `tb07` 1.58, `tb09` 1.38,
  two core designs 1.14 and 1.07, `tb10` 1.06, `tb17`
  1.05 and `tb19` 1.01 (its runs overlap); peak RSS falls by 3 to 23%
  (`tb21` 46.7 to 37.0 MB). The probe of the binding index takes 1.2%
  of `tb21`'s samples and the marker routing none, against 15.5% and
  9.5% before. Of the 18 perf rows (5 batched pairs) two ran slower, by 0.7%
  and 1.5%, within their spreads of 3.5 to 7.2%; with 15 pairs they run
  0.4% slower (`c_many_registers`) and 0.4% faster (`c_zero_delay`). The
  others run up to 21% faster (`v_scheduler`). Peak RSS of the rows is
  unchanged.

### Writes without row lookups

- **Trade-off:** after the cell work `change_begin` led `tb21`'s
  profile (15.8% of the samples): each deferred write looked its storage up
  in the wait-source row index and, without a row, in the clocking history
  index; with sampled-value clocks each write also looked up the clock
  signal record, and each check the history entry and the clock record
  again. In `tb21` 39 M row lookups found a row 11 M times, and 44 M
  history and 50 M clock lookups almost never; 28 M of the writes were
  commits of static NBA shadows, 21 M of them of storage without a row.
- **Decision:** two runtime changes, no generated-code change:
  - A filter of one bit per key sits in front of the wait-source row index,
    the clocking history index, the dependency binding index and the
    address indexes of sampled records and clock signals
    (`llg_address_filter_t` in `state.c`, `LLG_ADDRESS_FILTER_BITS` = 4 bits
    per index entry, a 32nd of the memory of 16-byte entries). A clear bit
    answers the lookup of a key the index lacks from one word; a set bit
    probes as before. Freed rows keep their bits; the filter counts its set
    bits and is rebuilt from the live rows once they outnumber the rows by
    an eighth of the index (`LLG_WAIT_SOURCE_FILTER_STALE_DIVISOR`), and on
    every growth. A row freed and created again for the same storage, as a
    waiter that re-arms after each wake makes, comes back to its own bit and
    never rebuilds it. In the three testbenches counted 1 to 15% of the
    absent keys pass. With the filter answering most misses, a row index of
    `LLG_WAIT_SOURCES_DENSE` (4096) entries or more may be three quarters
    full instead of half, for its memory; a smaller one stays at most half
    full, since its memory does not count and at three quarters the filter
    passes more absent keys into longer probe sequences (`tb19`'s 1474
    rows in 2048 entries probed 4.5 slots per lookup the filter passed).
  - A static NBA shadow keeps its target's row, or none (`nba_shadow_row`).
    Rows stay allocated for the runtime's lifetime (freed ones are pooled
    without their key), so a kept row is the target's while it still names
    the target. A kept absence found while the target's filter bit was
    clear holds until the filter gains a bit (`wait_source_new_bits`), so
    the rows of waiters that re-arm after each wake cost it nothing; one
    found behind a set bit holds until any row is created
    (`wait_source_inserts`); a new lifetime voids all. A register whose
    waiter leaves and comes back on every wake gets its pooled row back and
    still needs no lookup. A member's store passes the row its fanout
    subscription keeps. The shadow grows by 16 bytes, which the fuller row
    index pays for.
  - The rare paths these touch stay out of line (a shadow's lookup after a
    change, a row's release, the toggle and fire of markers): with the
    filter checks inlined around them GCC inlined them into the wake,
    write and publish paths of every store, which cost `prio_mux` 3 to 4%
    and an associative-array loop 1%.
  - Not taken: an epoch that every created or freed row advances, or one
    that every created row advances for the kept absences. They void the
    kept state whenever any waiter wakes and re-arms: `tb12` spent
    5.2%, then 3.5%, of its samples on the lookups they sent back. Not taken
    either: rebuilding the filter after each eighth of the index's worth of
    freed rows, which a clock's waiter made every few cycles on a small
    index (`prio_mux`: a million rebuilds in five million cycles).
  - Not taken: the plan's record per static storage that every store site
    names (its row, bindings and consumers, kept current wherever rows and
    bindings come and go). It costs memory for every storage, an index from
    address to record for the code that adds and removes rows, and a second
    store form beside the one every other writer (VPI, force, `ref`
    formals, DPI) uses; the kept row needs no code where rows change beyond
    clearing a freed row's key.
  - Not taken: a filter bit from the folded halves of the product. The top
    bits of one multiply put every other address of some power-of-two
    strides on few bits (in a study of strided keys up to 94% of the absent
    ones passed, against at most 1.6 times the density's rate folded), but
    such a key only costs the probe the filter would have saved, while the
    fold made `tb21` 2.5% slower (0 of 3 pairs faster).
- **Evidence:** CPU time of alternating base and tip runs of the same
  testbench executables on one CPU of an otherwise idle core set; outputs
  identical on all 38 testbenches. `tb21` runs 1.12 times as fast
  (5.67 s to 5.06 s), `tb12` 1.11, `tb10` 1.05,
  `tb17` 1.03, `tb19` 1.005 (1.007 in 12 alternating rounds) and
  a core design 1.00; peak RSS moves within the 256 kB step between runs
  of one binary (`tb21` 34.9 to 34.7 MB). Row, binding and address
  lookups take 7.4% of `tb21`'s samples, 6.3% of `tb12`'s and
  3.8% of `tb10`'s, against 18.3%, 14.9% and 5.7% before. What is
  left: binding lookups (up to 3.9%), the address indexes of sampled-value
  clocks and records (1.1 to 1.6%) and the row lookups of blocking writes
  from the model, which pass no row (0.8 to 2.1%). Of the 19 perf rows,
  `d_prio_mux` runs 1 to 2% faster, and within 0.7% either way when built
  with functions aligned to 64 bytes. With 15 batched pairs `v_mul65`
  stays 1.8 to 2.7% slower (also aligned), `c_wide_values` 1.2 to 1.6%,
  and `v_containers` 0.2 to 2.2%; neither design has rows or NBAs. For
  `v_containers` and an associative-array loop the cost came in two steps,
  with the filters and with the kept rows; moving the base's code by
  never-run padding, aligning its functions to 32, 64 or 128 bytes or
  padding its global state as the change does moves it by at most 1%.
  Peak RSS of the rows is unchanged.

### Nonblocking commits of registers nothing observes

- **Trade-off:** with rows kept per shadow (above), the NBA commit of a static
  shadow still wrote every register through the general publication
  (`sig_write_at`): the region test, the compare, the value-scope pin, a copy
  of the old value, the clocking-history lookup of `change_begin_at` and the
  consumers of `sig_publish` (sampled records, asynchronous aborts, monitors,
  waves, marked array cells, bound markers, timing terminals, watches), 21 to
  23 ns per committed register. In the commit-heavy testbenches 61 to 72% of
  the commits write a register with no row and none of those consumers, so
  the publication finds nothing to do.
- **Decision:** such a commit is a plain store under the rule combinational
  members take for their own stores, one rule in `combinational.c`
  (`plain_store_rule`, `plain_store_learn`, `plain_store_consumers`): a
  target without a row (`nba_shadow_row`), no active force (none, or every
  one released), no event-controlled assignment collecting writes, a value of the
  target's width of at most 64 bits, and the target's plain-store fact: no
  clocking history, bound marker, sampled history, clock signal, marked or
  sampled array cell or value-scope cell. The commit then compares, copies
  and runs the consumers of every write (asynchronous aborts, `$monitor`,
  waves) and opens no record (`nba_shadow_plain`, `nba_shadow_store` in
  `nonblocking.c`). The fact is cached per fanout and per shadow under
  `comb_observer_epoch`, which every registration of one of those consumers
  bumps (registrations of marked and sampled arrays now too); a value scope
  keys only cells of frames and its own, never storage a shadow or fanout
  names. A shadow keeps the fact in its `row` word while its target has no
  row (a row's address has its low bit clear; the fact sets it), so the
  shadow stays one 64-byte line, and the fact outlives the rows of other
  storage coming and going; a fanout keeps it in one word instead of an
  epoch and a byte (56 to 48 bytes). A build with `LLG_CO_DEBUG` learns the
  fact afresh at every plain store and stops on a stale one.
  - Not taken: a byte of its own for the fact (the prototype): the shadow
    grows to 72 bytes and `tb21`'s peak RSS by 1.9%.
  - Not taken: values wider than 64 bits (2 to 5% of the commits) keep the
    publication.
  - The commits into rows whose only subscriber is the members' fanout
    (25 to 33% of the commits in the same testbenches) mark the readers
    themselves: next section.
  - Kept as it was: the force gate tests the force table's size, which
    never shrinks, so after the first `force` of a run every plain store,
    of members and commits alike, publishes.
- **Evidence:** CPU time of alternating base and tip runs of the same
  executables from one path on one CPU, one exclusive timing hold per
  round; outputs identical. Reduced workload 6 (1,024 registers, 100,000
  cycles) runs 1.64 times as fast (20.9 to 12.8 ns per register turn),
  `tb12` 1.13, `tb07` 1.08, `tb15` 1.06, `tb09`
  1.05, a core-level testbench 1.01, `tb21` 1.16 (runs of 4.4 to
  5.8 s); peak RSS unchanged within the 256 kB step. Perf rows, ten rounds
  each: `v_assertions` -3.0%, `v_rtl_narrow` -2.2%, `v_scheduler_x10` -1.6%
  (tip faster in 8 or 9 of 10). `d_prio_mux` takes 4.3% longer in every
  round, yet 6.7% less, faster in every round, when both builds align
  functions to 64 bytes: its commits take only the plain path and the row
  path, which gains one bit test, so the move is code layout. The other
  rows stay within the spread of their millisecond runs.

### Nonblocking commits of registers only combinational members read

- **Trade-off:** after the plain stores above, the commit of a register
  whose row has only the members' subscription still opened a change record
  that the commit's check settled by walking the row and marking the
  readers: 25 to 33% of the commits in the commit-heavy testbenches, their
  records 61 to 77% of the cycles of that check. A member's own store marks
  the readers at the store instead. The members one level of the logic
  queues run in the order of their marks (decisions T1-D15, T1-D17), and the
  check marks them in the order of its records, so marking at the commit
  must not move a mark ahead of one that an earlier record's check makes.
- **Decision:** such a commit is a member's store (`comb_commit_store` in
  `combinational.c`): a plain store of at most 64 bits under the plain-store
  rule, otherwise the ordinary write, whose record the commit marks the
  readers for at once, as its check would (`comb_published`), so that the
  check marks nobody (`comb_marked`). Wide values keep that full
  publication; only the mark moves. The readers still run in the settle
  pass after the commit, on final values (T1-D11). The order holds by
  construction: `commit_nbas` takes this path only until the batch opens a
  record whose check marks members
  (`nba_change_marks_members`: a packed or real record of a row with the
  members' subscription, the row flag `comb`, that is no late cell and that
  no store marked for), and writes from then on, so every mark of a batch
  follows the order of its first writes either way. The scan reads each
  record once per batch. A shadow's target has one writer, so it is
  written once per batch and no reader is marked twice. A late cell, a
  forced target and the time-0 hold keep the ordinary commit. A build with
  `LLG_CO_DEBUG` checks at the end of every batch that no record opened
  before such a commit marks members at the check. The decision case
  `T1-D15_nonblocking_updates_wake_in_order` writes registers of each kind
  before a register only members read; without the stop it prints another
  order than a trusted commercial simulator, with it the same.
  - Not taken: only plain stores at the commit (the first version). One
    register wider than 64 bits early in the batch then held most
    candidates back: in five of the testbenches 69 to 97% of them.
  - Not taken: the member store and the batch's scan inlined into
    `commit_nbas`, which grew from 1,490 to 2,849 bytes (gcc -O2) and moved
    every function behind it: perf rows without a nonblocking assignment
    took up to 1.9% longer. Both are out of line (`LLG_NOINLINE`, placed
    hot and warm); the loop grows by 298 bytes.
  - Not taken: deciding the mark by comparing the value once more before
    the ordinary write (`comb_store_published`): 75% of the commits of
    `v_rtl_wide` take that path, which took 2.7% longer. The write opens a
    record only for a change, and the record holds the old value.
  - Open: late cells (dense arrays whose waiters are named one by one) mark
    their readers in the check's second pass, after every other record, so
    their commits keep records: 9 to 54% of these commits in the six
    testbenches (`tb21` the most).
- **Evidence:** CPU time of alternating base and tip runs of the same
  executables from one path on one CPU, one exclusive timing hold per
  round, base the branch it merges into; outputs identical. `tb15` runs
  1.13 times as fast (1.14 with functions aligned to 64 bytes),
  `tb09` 1.10 (1.07), `tb07` 1.09 (1.11), `tb21` 1.09
  (1.06), `tb12` 1.08 (1.13), reduced workload 6, which has almost
  no such commits, 1.02 (1.01), and a core-level testbench 0.99 (1.01),
  within its spread. Peak RSS is unchanged within the 256 kB step. Perf
  rows, ten rounds each: `v_rtl_narrow` -27.8% (-28.2% aligned) and
  `d_prio_mux` -10.1% (-17.6%), tip faster in every round. `v_rtl_wide`,
  whose eligible commits are all wider than 64 bits, takes 0.7% longer
  (1.3% aligned, tip faster in 2 and 4 of 10): those commits pay the call
  and the tests, and there is no plain commit behind them to set free.
  `c_wide_values`, which has no nonblocking assignment, moves by +0.8% and
  +1.9% with a negative aligned minimum. `c_tasks` gains 0.7% (1.0%). Six
  rows change sign with alignment; the others stay within the spread of
  their millisecond runs.

### Time steps that visit only regions with work

- **Trade-off:** a time step ran every one of the 26 region queues and asked
  each run of regions whether it had work, region by region: per clock cycle
  of a design with one clock (two steps) 50 region queue runs, each with a
  callback take, a dequeue and two net and switch flushes, and about 190
  pending tests that each scanned the region callbacks. On sixteen
  registers clocked every 2 ns that was a quarter of the run. The region
  order, the PLI control points, the zero-delay pass count and the region
  that is current when anything runs must not change.
- **Decision:**
  - One word, `g.queued_regions`, has a bit per region whose process queue
    is not empty, set where a process is queued and cleared where a queue
    empties (`region_queue_note`). A pending test over a run of regions is
    one mask test, plus pending combinational members for Active and the
    region callbacks only when the earliest one is due now.
  - A region with no process, callback, member or held switch work is not
    drained: it only becomes current. Outside a drain the net and switch
    flush that ends one has work only while switch networks hold it for the
    first region that may update nets, which the test includes. A drain that
    empties returns without a second flush.
  - The Observed, reactive, Pre-Postponed and Postponed sets test first
    whether their regions or their own steps (checker variables, assertions,
    deferred reports, zombie fork groups, monitors, strobes) have work; an
    idle set only makes its last region current. The idleness tests of
    deferred and Postponed reports sit beside the code they skip.
  - A timed wake searched the zero-delay queues of all 26 regions for the
    wait; a `#0` wait sits in its resume region's queue, so the wake
    searches that one.
  - `LLG_CO_DEBUG` checks every skipped region against its queue,
    callbacks, members and deferred work, and the summary against every
    queue.
- **Evidence:** CPU time of alternating base and tip runs (three pairs, five
  for the reduced case) of the same executables from one fixed path on an
  idle core; outputs identical. Sixteen registers clocked ten million times
  (`mode 1` of the reduced workloads) run 1.35 times as fast (11.31 s to
  8.39 s); `tb08` 1.073 (105.0 s to 97.9 s), `tb16` 1.13, `tb15`
  1.06, `tb14` 1.015 and `tb19` 1.006. Region queue runs per cycle
  of `tb08` fall from 49.8 to 2.95 (`-pg` counts). Peak RSS is unchanged
  (`tb19` moves by one 256 KiB step either way between runs of the same
  executable). Of the 18 perf rows (5 batched pairs) `prio_mux` runs 36%
  faster and `zero_delay_churn` 6%; the six slower by over 0.5% were re-run
  with 100 pairs: `mul65` +1.1%, `assertions` +0.8% and `many_processes`
  +1.4% (spreads 7 to 19%), and with both sides built with
  `-falign-functions=64` +0.2%, -0.4% and -0.2%; `mul65` never leaves one
  process turn, so its change is the runtime archive's code layout.

### Narrow shadow updates by their words; rare step work behind one word

- **Trade-off:** a changing update of a static shadow of at most 64 bits
  decoded the variable's width and sign from its descriptor and tested the
  region on every call, and 93% of the shadows of a large design model
  started 32 bytes into a cache line, so an update and a commit each read
  two lines of the shadow. The step loop tested the region callbacks, the
  inertial updates, the switch networks and the delayed nonblocking updates
  in every pending test, although most steps of most designs have none of
  them. The update order, the commit order of every batch (T1-D11, T1-D18)
  and the region order must not change.
- **Decision:**
  - `llg_nba_shadow_update_v` stores the two words into the shadow's value,
    which keeps the variable's shape from its first update on; its sites run
    in Active-region turns, so only `LLG_CO_DEBUG` tests the region.
  - `llg_nba_shadow_t` starts a cache line and is whole lines by
    construction: its fields share a union with 64-byte-aligned line bytes
    (one line on the compact backend and 32-bit targets, two for the legacy
    descriptor), so no backend pads the type for the alignment (MSVC C4324);
    `_Static_assert`s check the size and alignment.
  - One word, `g.rare_work`, is set where a region callback, an inertial
    update or switch work is queued and recomputed when time advances; the
    pending tests read the lists only while it is set. Delayed nonblocking
    updates join the queues when time advances to them (`step_advanced`),
    since one is always due later than its issue, so the NBA pending tests
    read only the queue heads and the held shadows; `commit_nbas` still
    promotes them for a commit outside the step loop. `LLG_CO_DEBUG` checks
    the word and the promotion.
  - Not kept: requesting the target and row of the shadow a few places
    ahead while committing (from the held list or from an array of held
    shadows), and committing an always procedure's shadows as one group
    (the targets are separate descriptors with separate readers, so there is
    no wider compare or single fan-out to share).
- **Evidence:** outputs unchanged: the 38 design testbenches (log hashes),
  48 fixtures of the reached areas in the default, `--no-opt`, `--vpi` and
  `--wave` modes, and the focused suites, also under `LLG_CO_DEBUG`. Sampled
  profiles of `-g` builds (997 Hz, base and tip run side by side): the
  update's share falls from 2.0-2.2% to 1.4-1.5% of `tb04`'s samples, and the
  step loop's own share of `tb08` (the commit inlined) from 9.7% to 7.7%. The
  commit is bound by the misses on the shadows, rows, targets and fan-outs a
  batch touches: requesting them ahead (both forms) moved the stall into the
  request instead of removing it (`tb04` 0.983 and 0.992 in paired runs), so
  neither was kept. Final pass, five alternating rounds per testbench on one
  core each under a load that varied by up to 40% between rounds (paired
  median, rounds faster): `tb04` 1.028 (4/5), `tb02` 1.009 (4/5), `tb08`
  1.018 (4/5), `tb19` 0.983 (2/5). Perf rows (19, 5 batched rounds; the nine
  above +1.5% rerun with 10): all within -3.9% and +0.9%. Peak RSS unchanged
  within the 256 KiB steps of the runs (`tb04` +36 kB of 194 MB).

### Observed passes, sampled reads and sampled consumers

- **Trade-off:** three costs grew with the assertions and sampled reads of a
  model rather than with what a time step did with them. Every Observed pass
  visited every concurrent assertion (`run_concurrent_assertions`) and every
  Preponed step cleared every assertion's events: a design with 220
  assertions on one clock spent two visits per assertion per cycle, one of
  them in the pass of the falling edge that clocks none. Every sampled read
  looked its record up by address (`llg_sampled_copy`) and copied the image
  into a temporary, and a sampled operand at a lazy position (`a && b`) kept
  its tree out of the native narrow form. A deferred write looked its signal
  up among the clock signals for gated sampled clocks even where no clock
  has a gate, and a write between the dense sampled cell images searched
  them.
- **Decision:**
  - An edge marks each assertion it reaches in a bitmap over the
    registration positions (`g.assertion_marks`, with one summary bit per
    word), and the Observed pass and the Preponed clearing walk the marked
    assertions in registration order, the order of the former walk. An
    assertion with global clocking future functions stays marked; a maturing
    procedural instance marks its assertion for the pass, so an attempt it
    begins meets its `disable iff` in the same pass. An unmarked assertion's
    visit did nothing: it holds no event, and a `disable iff` that holds has
    no attempt left (its watch discarded them); `LLG_CO_DEBUG` checks this
    before every pass. A change that is none of the edges a signal's
    assertions take visits none of them (`assertion_edges`).
  - The registration of a sampled signal returns its image, which keeps its
    address until cleanup, and the model keeps it in `llg_sampled_<signal>`.
    A read borrows the image: an operand needs no lookup and no copy, and a
    sampled leaf is a plain leaf of a native tree at any position.
  - A deferred write latches sampled clock gates only while a gated edge
    clock is registered (`sampled_edge_gates`). A write within the bounds of
    the dense images searches them only when a granule map over those bounds
    (`fixed_dense_map`, cache-line granules, at most
    `LLG_SAMPLED_CELL_MAP_MAX_BITS` bits over three times the images' span)
    marks its address; registration in address order rebuilds the map a
    logarithmic number of times.
  - Not taken: a storage record named at every store site, which would
    remove the wait-source and dependency lookups that remain per write
    (about 3% of `tb21`); and the clock lookup of a settled change
    (`clock_consumers_changed`), which could come from the clocking history
    entry only if every clock signal had one, adding a history record to
    every write of an assertion clock.
- **Evidence:** CPU time of alternating base and tip runs of the same
  executables from one fixed path on one core of a shared host (load 11-30),
  outputs identical, and the same outputs for 38 user testbenches and every
  fixture and perf design in the default, `--no-opt` and `--vpi` modes.
  `tb19` (220 assertions on one clock) 1.26 times as fast with the first
  two changes (8.25 s to 6.56 s, three pairs) and 1.14 with all (five pairs,
  load 17); `tb13` 1.15 and 1.10, `tb14` 1.14 and 1.07,
  `tb21` 1.02 and 1.04, and a 100-second testbench of another design 1.05
  (three pairs, 104.2 s to 99.6 s). Without the lazy-position leaves `tb19`
  and `tb13` are about 5% slower (three pairs each). In `tb21` the sampled reads' lookups
  fall from 1.9% of the samples to under 0.1% and the sampled-cell search from
  0.6% to none; in `tb19` the sampled reads (5.8% of the samples with their
  lookups) are gone and the Preponed step falls from 2.1% to 0.8%. Peak RSS
  rises where assertion predicates now evaluate natively: their code has a
  native and an exact path (19% larger in `tb21`, text +1.7%), so
  `tb21` peaks 1.2% higher (34.7 to 35.1 MB, medians of ten runs; 0.5%
  without the lazy-position leaves) and `tb19` and the 100-second testbench
  one 256 KiB step (1.0%); `tb13` and `tb14` are unchanged. Of
  the 19 perf rows (9 batched pairs) `assertions` runs 9.9% faster; the eight
  slower by over 0.5% have no assertion or sampled read and change sign
  between reruns (25 pairs, spreads 12-120% on the shared host) and with both
  sides built with `-falign-functions=64`: `many_registers` +7.8%, +10.0% and
  -4.5%, `many_masked` +2.3%, +2.0% and +6.7%, the others within ±2.6%.

### Step checks only when a limit is set

- **Trade-off:** every loop back-edge, process back-edge and clock domain
  member turn called `llg_budget_point`, which found the current process,
  compared its step time with the current time and counted a step, although
  the process step limit is off unless a run sets one (SB-D3). On
  `tb17` half of those calls were member turns and a quarter loop
  back-edges. `LLG_PROCESS_STEP_LIMIT` must keep its meaning when it is set.
- **Decision:** the limit configuration sets `llg_process_steps_limited` once
  at initialization when the effective limit (from any of its sources) is
  finite, and generated code calls the in-line `llg_budget_check`, which
  tests that flag before anything else; without a limit a check makes no
  call and counts nothing. With a limit the counts, the stopping step, the
  message and the exit status are the same. The in-line wrapper was chosen
  over writing the flag test into the model text at each site: both give the
  same code size within inlining noise (`tb21` +416 bytes, `tb17`
  -1.6 KB for the written-out form), the written-out form was never faster
  (`tb17` 0.90x, three pairs) and its text is longer at every site.
  `LLG_CO_DEBUG` builds always call, so the runtime-service check of an
  exiting process still runs at every point.
- **Evidence:** CPU time of alternating base and tip runs of the same
  executables from one fixed path on CPU 30 (load 6 to 12); outputs
  identical on the 38 testbenches. `tb08` 1.051 (76.1 s to 72.4 s, 3/3),
  `tb19` 1.025 (4/5), `tb17` 1.008 (4/5), `tb21` 1.004 (2/5,
  even), `tb01` 1.032 (848 s to
  822 s, one pair). Text grows by 0.05% on `tb21`, 0.24% on `tb19` (the
  flag test sits in front of the call, which stays out of line), at most
  1.1 KB on the perf rows; peak RSS is unchanged on every testbench and
  row. Of the perf rows (5 batched pairs) five were above +0.5% and were
  re-run with 100 pairs: `testbench_tasks`, `wide_values` and
  `rtl_narrow` settle at 0.0%, -0.3% and 0.0%, `scheduler` at +0.7% and, with
  both sides built with `-falign-functions=64`, 0.0%. `prio_mux` stays at
  +2.0% (+1.2% aligned, spreads 6 to 12%): its only step sites (the clock
  process's back-edge twice a cycle and the member turn once) became a load
  and a test in place of a call, and the runtime's data addresses are
  unchanged, so the difference is the position of the runtime's code, which
  moved by 64 bytes.

### Narrow values by their words

- **Trade-off:** after narrow trees and narrow owners, the native result of
  a tree of at most 64 bits was still put into a temporary descriptor, which
  its store (a nonblocking shadow, a frame cell, a combinational member's
  output, a net) read back to compare and copy; a run-time index was
  converted from a descriptor; and every leaf test compared the leaf's width
  and sign with the planned shape besides reading its unknown plane. Values
  with X or Z must stay exact, the order of shadow holds, commits and change
  records must not move (T1-D11, T1-D15, T1-D17), and a frame cell's store
  keeps its region rules (read-only regions, Postponed private evaluation,
  asynchronous aborts).
- **Decision:** storage, locals, formals, array cells and pooled constants
  keep the width and sign of their type once the model's defaults ran (the
  static shape), so a leaf of those tests only its unknown plane
  (`LLG_NV_B`); a temporary keeps the shape compare (`LLG_NV_TB`). A build
  with `LLG_CO_DEBUG` checks the shape at every storage store and every
  read by words. A whole store of 1 to 64 bits into a shadowed variable or
  cell, a member's output or an unobserved frame cell takes the
  value's two VPI words from the tree's native branch (`llg_nba_shadow_v`,
  `llg_nba_element_shadow_v`, `llg_comb_store_v`, `llg_ba_local_v`; a plain
  net's store takes one entry per site, [by its
  words](#plain-net-stores-by-their-words);
  [storage](../src/sim/emit_c/storage.md#narrow-owners),
  [evaluation](../src/sim/emit_c/evaluation.md)); the exact branch, which
  runs only for X or Z, keeps the descriptor entry with its result, and a
  narrow run-time index converts from the words on the native path
  (`llg_nv_index_i64`). Each branch is one call, so no C local is added and
  unoptimized frames keep their size. The out-of-line word entries take the
  shape from their target. The class of a value (`emit_c::owned::value_class`,
  `rt/value/class.h`) names its C type for the stages that follow; a frame
  cell stays a descriptor that the hot stores read and write by words.
  - Not taken: the exact branch calling the word entry with its result's
    words. Every site then held a second in-line copy of the shadow entry
    and of the index conversion: executable text grew by 0.5% on `tb08` and
    0.8% on `tb22` against the base, while this form shrinks it.
  - Not taken: arguments and returns of functions and tasks by words. The
    callee copies each formal into its frame cell, so the caller's
    temporary stays unless every call site gets word locals, which grow
    unoptimized frames with the body.
  - The rejected in-lining of `llg_ba_local` (below) stays rejected; the
    word entry is out of line like the descriptor one.
- **Evidence:** CPU time of alternating base and tip runs of the same
  executables from one path on one CPU, one exclusive timing hold per
  round; outputs identical, and the 38 design testbenches give the same
  output with the tip's models built with `LLG_CO_DEBUG` (shape checks on).
  The host carried other load (load average 2 to 20). `tb22` runs 1.24 times
  as fast (3/3), `tb01` 1.24 (one pair, 596 s to 482 s), reduced
  workload 6 1.21 (3/3), `tb08` 1.20 (2/2), workload 1 1.17 (1.25 in a pass
  of the first form at lower load), `tb28` 1.16, `tb21` 1.09,
  workload 3 1.09, workload 2 1.07 (2/3), `core` 1.05 (2/2), `tb19`
  1.03, `tb14` 1.01 (2/3). Peak RSS is unchanged within the 256 kB
  step. Executable text is 0.0% to 1.6% smaller on the seven design models
  (`tb19` 3.50 to 3.45 MB, `core` 5.50 to 5.45 MB) while their C grows
  by -0.3% to 1.9% in bytes; single clean C builds took -15% to +11%.
  Perf rows, ten rounds each, plain build (and with
  `-falign-functions=64` on both sides): `prio_mux` -8.1% (-10.6%),
  `rtl_datapath.sv` narrow -3.7% (-1.7%), `scheduler.sv` -1.9% (-1.1%) and
  -2.4% in the ten-times row (-2.1%), the 2,000-register corpus row -1.1%
  (-1.3%), `zero_delay_churn` -0.6% (-1.0%), `wide_values` -0.5%
  (-0.6%). `containers.sv` takes 0.8% longer (0.9% aligned, tip faster in
  1 and 2 of 10): its model is the same but for two shape tests of
  temporaries, and the link-time optimizer inlines the runtime's queue code
  differently (`llg_q_read_integer` is no longer inlined into
  `llg_q_full_to`). `mul65.sv` moves by +1.4%
  (tip spread 15%) and -1.1% aligned, `gen64_proto.sv` by +0.6% and +0.2%
  aligned; the other rows stay within 0.5%.

### Constant assertions and the predicate assertion visit

- **Trade-off:** on clocked testbenches with many concurrent assertions the
  assertion path took 12-19% of the samples (`run_concurrent_assertions`
  13.1% of `core`, 19.1% of `tb19`), although no assertion failed and
  none had a pass or fail action that ran: per clock edge `core` visits 791
  predicate assertions, 406 of them without an antecedent, 355 with a false
  one and 12 `|=>` attempts that live one clock. The predicates themselves
  were 7.2% and 10.0%, most of it at their entry: 446 small functions spread
  over 3.2 MB of text, reached through pointers. 273 of `core`'s 791 and 67
  of `tb19`'s 226 assertions were parameter checks whose property is a
  constant that holds (`assert property (@(posedge clk) DEPTH >= 2)`), each
  tick a call of one shared `return 1` that nothing could observe. The
  machinery's own samples were mostly cache-line misses on record fields
  spread over its lines (the predicate pointers, `future_clock`, `property`,
  `consequent_sequence`), some of them in the clock walk, and a
  `calloc`/`free` per `|=>` attempt.
- **Decision:**
  - A model does not register or render an `assert` or `assume` whose
    whole property is a constant that is true as a condition (a known 1
    bit, a nonzero real) after optimization and that has no pass action,
    antecedent, sequence or property form, accept/reject control or
    procedural, single-attempt, future or end-point role
    (`IrModel::evaluated_assertions`); its fail action's descriptor, which
    nothing references, is marked maybe-unused. Every attempt of it
    passes nonvacuously at its first tick: no vacuity is counted, no fail
    action can run and a disabled attempt runs no action (IEEE 1800-2009
    16.15.1), so without assertion coverage tables nothing shows it was
    evaluated. A model with coverage tables (VPI, `$coverage_*`, which count
    and call back every attempt) and an assume that a free checker variable
    set names keep every assertion. The check is static and per assertion;
    an X or Z constant, a cover and an expect stay registered.
  - The hot part carries whether the assertion's engine takes clock events
    and the predicate engine's pending edge, so the clock walk reads and
    writes only the hot array. The record's fields an Observed visit of a
    predicate assertion reads come first, in two lines; records are laid
    out in registration order on line boundaries, in blocks of
    `LLG_ASSERTION_RECORD_BLOCK_MIN` (8) records doubling up to
    `LLG_ASSERTION_RECORD_BLOCK_MAX` (1024) that only cleanup frees, so a
    pass over marked assertions reads records in address order. Ended
    predicate attempts go to a free list (`g.assertion_attempt_free`) that
    new attempts take from; it holds at most the largest number of attempts
    that were alive together.
  - Results, actions, messages and their order are unchanged. Memory: the
    unused part of the last block (fewer records than that block holds, at
    most 1,024 records of 512 bytes) against one allocation per record.
- **Evidence:** CPU time of alternating base (dev) and tip runs of the same
  executables from one fixed path on CPU 30; other work on the host put the
  load at 7 to 20. Outputs identical on every run. `tb19` 1.106 (5.17 s
  to 4.76 s, 5/5), `core` 1.28 (3/3, spreads 15-30%; at load 5 to 11 the
  prototype of the constant assertions alone gave 1.081, 2/2), `top` 1.126
  (95.5 s to 85.2 s, 2/2). The layout and attempt changes alone: `tb19`
  1.000 (best runs 1.037, 2/5), `core` 0.99 (1/3), 4,000 predicate
  assertions on one clock (synthetic, 50,000 cycles) 1.042 (4/5). Text
  shrinks by 1.8% (`tb19`), 2.7% (`core`) and 3.0% (`top`); peak RSS is
  unchanged on `tb19` and 0.45 MB lower on the other two. Of the perf
  rows (10 pairs), `v_assertions` is 1.2% faster (6/10); seven rows were
  above +0.5% and were re-run with both sides built with
  `-falign-functions=64`: all but two settle at +0.24% or below. `d_fifo`
  stays at +0.9% (spreads 12-14%) and `d_comb` at +1.0% (1/10); timed again
  against the tip without the layout change, whose executables are
  byte-identical to the base's, `d_comb` is +0.3% (2/10) and `d_fifo`
  +0.2%. Neither row has an assertion: they run 2.2 ms, mostly startup, and
  move with the position of the runtime's code.

### Wide values by their words

- **Trade-off:** a packed value of 65 to 4096 bits was a heap descriptor
  through every step: each operator of a wide expression allocated and freed
  a temporary, a selected store cloned the whole target, set the bits and
  stored the clone, the publication of a wide write registered two owned
  snapshots in a value scope, a reused change record resized its kept old
  value whenever it served a value of another width, and an alias view of a
  wide net rebuilt its whole value through part selects. Values with X or Z
  must stay exact, the publication order and change records must not move
  (T1-D11, T1-D15, T1-D17), and the B plane is allocated only while a value
  holds X or Z (decision 3 of the value-type plan).
- **Decision:** wide storage stays a compact descriptor (A out of line, B only
  while X/Z). Generated code computes a tree of pure wide operators on the
  leaves' A words with the kernels of `src/sim/rt/value/words.h`
  (`src/sim/emit_c/owned/wide.rs`) behind the narrow trees' test, into the
  static scratch `llg_class_words` (`LLG_CLASS_TREE_WORDS`, 256 words), and a
  whole store reads the result through the borrowed view `llg_class_view`;
  wide comparisons and reductions are narrow nodes over such trees. Each
  kernel call is a statement of its own over constants and loads: Clang at
  -O0 gives every value live across a call a stack slot of its own, so
  nested calls grew a long function's frame with its length (8,920 bytes
  for 128 statement pairs against 792 for one, `tests/sim_stack_bounds.rs`). The
  kernels are plain loops with a constant word count, which GCC and Clang
  vectorise at the model's baseline ISA (decision 4: no ISA option, no
  intrinsics). The compact library's wide compares share the kernels. The
  runtime publishes a wide write from pooled snapshot words, writes a
  selected store of a wide variable in place (`llg_ba_selected`,
  `llg_ba_local_selected`), keeps change records on free lists by word count
  with their old-value words (a miss takes an idle record of another count
  before it allocates, so records never outnumber those once open together,
  as with one list), compares and copies known ranges word-wise, and composes
  the rewritten value of a wide alias view in pooled words after skipping
  views whose parts are current. The pools (1,040 bytes) are the last fields
  of the runtime state, a bit per nonempty list spares a take that misses its
  own list the scan of the others, and that miss, which scans or allocates,
  and the publication of a wide write (`sig_write_wide`) are functions of
  their own. The first form put the pools between the change records' and
  the scheduler's fields, scanned the wide lists on every narrow miss and
  kept the wide paths in the narrow ones: `prio_mux`, whose model does not
  change, ran 10 to 12% slower; with the pools moved last but that code kept
  it was still 9.6% slower (same model, only the runtime swapped, six rounds
  each). Sampled profiles put 2.9 points of the 11% in the change-record
  functions and the rest in unchanged scheduler functions.
  - Not taken: wide storage in line (`bw<N>`/`lw<N>` cells). It needs the
    value views of card T2, which the plan gates; the static choice per
    storage kind stays the descriptor.
  - Not taken: a pool of nonblocking update records keeping their value
    words. It made rows with many nonblocking updates faster
    (`scheduler.sv` -4.7%, -7.2% in the ten-times row, the masked corpus
    row -3.3%) and showed no peak RSS difference on two design models, but
    it never returns records to the allocator: one burst of updates (an
    array cleared at time zero) would keep all its records for the whole
    run, and a bounded pool already cost peak RSS on the register corpus
    (rejected below). A pool of bare records trimmed by time window
    followed (committed nonblocking records in a trimmed pool, below).
  - Not taken: out-of-line kernels for large word counts. The kernels are
    small loops, and executable text grew by at most 0.5% on the measured
    models (evidence below).
- **Evidence:** CPU time of alternating base and tip runs of the same
  executables from one path on one CPU, one exclusive timing hold per
  round, three pairs each at load 2.3 to 8.4; outputs identical.
  `tb20` runs 1.34 times as fast, `tb14` 1.16, `tb19` 1.12,
  `tb10` 1.10, `tb12` 1.06, `tb21` 1.04, and
  `tb03` 1.06 in one pair (258 s to 245 s). Peak RSS stays in
  the allocator's 256 kB steps: real runs of `tb21` span 33.3 to 34.0
  MB for the base and 33.6 to 33.8 MB for the tip over six runs each,
  `tb12` 32.2 to 32.8 and 32.5 to 32.8 MB over four. Executable
  text of the seven design models moves by -0.4% to +0.5% (+0.2% in all);
  single clean C builds of the same sources measured -9% to +17% per model
  within a pass, noise. Perf rows, ten rounds each (aligned in parentheses
  for rows moving more than 0.5%): `mul65.sv` -55.2% (-55.8%),
  `rtl_datapath.sv` wide -40.5% (-41.2%), `zero_delay_churn` -19.1%
  (-19.0%), `containers.sv` -12.2% (-12.0%), `wide_values` -8.4% (-8.2%),
  `assertions.sv` -0.7% (-1.3%), the 2,000-register corpus rows -1.3%
  (-2.0%) and -0.6% (0.0%). Rows of narrow designs move with the position
  of the runtime's code: `rtl_datapath.sv` narrow +1.4% (-0.4%), `comb`
  +0.8% (-0.4%), `fifo` +0.6% (+0.4%), `cpu` +0.6% (+0.4%), `tasks` +0.9%
  (+0.7%), `scheduler.sv` +0.8% (+1.7%); `prio_mux` +5.9% (+5.9%) in this
  pass, +9.9% in a later one, attributed and reduced above. The 38
  design testbenches give the same
  output with the tip's models built with `LLG_CO_DEBUG`. Clang at -O0
  keeps a long function's frame at one size (840 bytes for a body of 320
  wide statements, `long_wide_body.sv`).

### Predicate assertions evaluated per clock edge

- **Trade-off:** after
  [the constant assertions](#constant-assertions-and-the-predicate-assertion-visit)
  the assertion path still took 16.6% of the samples of `tb19`: each
  edge marked every assertion it reached through its hot part, and the
  Observed pass visited each marked one, called its antecedent and
  consequent through pointers (8.9% in those functions, most of it at their
  entry: a frame of `sv4_t` temporaries, a copy and a truth conversion) and
  recorded a result that was almost always a vacuous or a quiet success.
  All 153 assertions `tb19` registers are predicates without a pass
  action, and 517 of the 518 of `core`.
- **Decision:**
  - A model groups each `assert` and `assume` of a predicate property (an
    optional antecedent, `|->` or `|=>`, a consequent) with no pass action,
    sequence, property program, accept/reject control, clock gate or
    procedural, single-attempt, future or end-point role, whose predicates
    use only constants, signals, fixed array elements, operators, selects,
    conversions and the sampled-value and bit-query functions
    (`IrAssertion::batchable`), into one batch per leading clock edge in
    registration order, unless the model keeps assertion coverage tables
    (VPI, `$coverage_*`) or a free checker variable set names the assume.
    The choice is static and per assertion; nothing falls back at run time.
  - Generated chunk functions of `ASSERTION_BATCH_CHUNK` (8) members
    evaluate each member's first evaluation in line with native conditions,
    reading each `disable iff` signal once per chunk. Larger chunks run
    no faster and slow the whole-program (LTO) link of the model; smaller
    ones lose part of the gain. A false antecedent is
    counted as a vacuous success and a consequent that holds is a quiet
    pass; a failure, a `|=>` attempt that lives on and a member with
    attempts in progress hand their predicate values to the member's
    record, which the Observed pass then visits in registration order as
    before. Messages, actions, results and their order are unchanged: the
    quiet outcomes show only in the vacuity count, and the predicates read
    only Preponed images and sampled histories, which nothing changes in
    the Observed region, and report nothing.
  - The runtime keeps one state byte per position (`g.assertion_state`):
    edge, off and attempts in progress, mirrored at every control, result
    and end of attempts. An edge reaches a batch through its clock signal's
    record and sets the edge bit of each member that is enabled or has
    attempts, without a mark or a hot-part access; a batch whose members are
    all off stays out of the Observed pass.
- **Evidence:** CPU time of alternating base (dev) and tip runs of the same
  executables from one fixed path on CPU 30 at load 2 to 5, outputs
  identical on every run: `tb19` 1.168 (4.67 s to 4.00 s, 3/3), `core`
  1.034 (50.0 s to 48.3 s, 2/2), `tb21` 1.019 (3.04 s to 2.98 s, 3/3).
  In `tb19` the Observed pass falls from 16.6% to 7.3% of the samples,
  the predicate functions (8.9%) are gone and the clock walk falls from
  2.4% to 0.5%. Peak RSS changes by at most 0.5 MB on seven models (2 to
  624 batched assertions). The chunk size was chosen over 4, 8, 16 and 64
  members (unlocked runs, one to four rounds): on `tb19` 1.172, 1.178,
  1.170 and 1.197, on `core` 1.018, 1.041, 1.046 and 1.045, while the LTO
  link CPU of `tb19` was 30.1 s, 27.8 s, 35.1 s and 38.9 s (base 30.8 s)
  and of `tb21` 44.2 s, 45.0 s and 51.3 s up to 16 (base 39.6 s).
  With 8, the text grows by 0.3% to 6.6% (`tb19` 2.1%, `core` 3.2%,
  `tb21` 6.6%) and the clean C build with two jobs by -1% to 15%
  (`tb19` 14.8 s to 17.0 s, `tb21` 25.1 s to 28.1 s, `core` 34.9 s
  to 36.8 s); the generated C grows by under 0.3%. The chunks take the
  size of the predicate functions they replace (`tb21` 19% more); the
  rest of the growth is process bodies and runtime code that the link
  inlines differently. A synthetic design of 10,000 predicate assertions
  in four shapes on three clock edges: generation 29.6 s to 24.2 s, clean
  C build with 14 jobs 73.3 s to 55.0 s, text 15.5 MB to 17.0 MB (the
  chunks take 18% more than the predicate functions they replace, the
  registration function 19% less), run 1.24 s to 0.46 s. At 100,000
  assertions generation takes 420 s and 413 s at 7.5 GB and the C grows
  from 372 MB to 379 MB. Compiling its 32 units with 14 jobs takes 2,441 s
  and 1,136 s until the last one (3,132 s and 1,663 s in all; load 7 to 18
  during the base's, 2.5 to 3 at the start and end of the tip's); in
  both, the last is the unit with the registration function, which makes
  one call per assertion, and the predicate or chunk functions. The
  base's LTO link was stopped after 72 minutes; the tip's was not run.
  Of the 19 perf rows (10 pairs), the
  six above +0.5% and nine others were timed again with both sides built
  with `-falign-functions=64`: all but two then move by 0.51% or less.
  Neither of the two has a batched assertion, and their generated C is
  identical but for the runtime. `d_prio_mux` (no assertion) is +9.7%
  (0/10) and +2.8% aligned (1/10); its hot functions keep their size and
  its profile adds samples in unchanged code, so it moves with the
  position of the runtime's code. `v_assertions` (every assertion has a
  pass action) is -0.2% and +1.1% aligned (0/10).

### Registration from constant tables

- **Trade-off:** a model registered each sampled signal, cell image, sampled
  clock, history domain, assertion batch, concurrent assertion (and each of
  its rarer roles) and free checker variable set with its own call in
  `llg_model_assertions_init`. At 100,000 assertions that one function kept
  its unit compiling for 19 to 40 minutes and the LTO link from finishing in
  72 minutes. Tables of rows that held pointers put the data in
  `.data.rel.ro` instead, where each pointer costs a load-time relocation in
  a position-independent executable and dirties its page: about 140 bytes of
  resident memory per assertion more than the calls took. Relative
  relocations packed by the linker (`DT_RELR`) would shrink the relocation
  records but not the dirty pages, and not every toolchain has them.
- **Decision:**
  - Registration data are `static const` tables of
    `REGISTRATION_TABLE_ROWS` (1024) rows of designated initializers, one
    table of tables per category, and one runtime call per category
    (`rt/llg_rt.h`, registration tables). The registration function keeps a
    fixed size and the unit split spreads the tables like other data;
    registration runs once, so the row count does not reach the simulation.
  - Rows hold no address. Their 16-bit fields index the table's references,
    which a cold function per table stores in code (through a `volatile`
    pointer, so compilers do not gather the addresses into relocated vector
    constants), and the table's text pool. The rows stay in clean read-only
    pages with no relocation, and the references cost one store each in code
    that runs once. A table also ends at 4096 references or 65,000 pool
    bytes (16-bit fields; MSVC takes at most 65,535 bytes in one
    concatenated literal).
  - Registration reads rows but not text, which is read only when it is
    reported: the pools of a call follow all of its rows, and registration
    bounds a text field by the pool size without reading the pool. Fault
    around maps the neighbours of a page that a run reads, so text between
    rows was resident at 10,000 assertions.
  - Each call registers its rows in order through the checks of a single
    registration, so registration order, VPI iteration, controls and
    messages are those of the calls. A batch member takes the position of
    its row, which the runtime records, so the model emits no positions.
  - Registration is linear in its rows: end points grow by doubling, free
    variable sets append at a kept tail, and the cell image index grows by
    doubling and is searched by base. Its code is in the outlying section
    (`LLG_OUTLYING`), behind the hot runtime code. The frontend finds a type
    by its dense identity instead of searching the snapshot's types for
    each cast, which had made the import of 100,000 generate blocks
    quadratic.
- **Evidence:** the synthetic design of the section above, release `llg`,
  models built with 13 jobs and no compiler cache:
  - Generation in alternating pairs on one CPU: at 10,000 assertions tip
    faster 4/4, median -1.6%, peak RSS 771 MB against 772 MB; at 100,000
    99.7 s to 77.0 s (2/2), peak RSS 7.40 GB to 7.26 and 7.37 GB. The
    import of 100,000 takes 41.6 s against 18.6 s (stage profile).
  - C build at 10,000: 48 s to 24 s without LTO (longest unit 46.6 s, the
    one with the registration function), 67 s to 43 s with it; at 1,000
    about 30 s in both, most of it the runtime. At 100,000 the calls kept a
    unit compiling for 19 to 40 minutes; rows build in 264 s without LTO
    (32 units of up to 100 s) and 226 s with it (link 194 s).
  - Load-time relocations at 1,000 assertions (no LTO): 3,372 for the calls,
    8,508 for rows of pointers, 3,257 for rows of indices.
  - Peak RSS of the run, median of 10 alternating runs: at 10,000
    assertions 25,388 kB for the calls, 27.0 MB for rows of pointers, and
    25,452 kB for rows of indices without LTO (25,706 kB with the text
    between the rows); with LTO 25,162 kB against 24,940 kB. At 100,000,
    without LTO, 218,294 kB for rows of pointers against 201,140 kB for rows
    of indices (202,598 kB with LTO), with 812,809 against 300,548
    relocations, the rest those of other model data. Two testbenches with
    few assertions, 6 runs each: 25,600 kB against 25,600 kB and 29,846 kB
    against 29,794 kB.
  - Perf rows, 10 pairs: `v_assertions` (160 registered assertions) +1.4%
    plain, +0.3% with both models built as one unit (the tip's smaller model
    C fits one unit, the base's two) and +1.8% with both built with
    `-falign-functions=64`. `d_prio_mux` registers nothing and its model C
    is the base's; it is +7.1% plain and -5.9% aligned (10/10), since the
    runtime is one translation unit and its other registration functions
    move and inline the rest differently. With the code placement of the
    runtime on both sides (ten rounds per row, plain, rows in parallel at
    load 6 to 25): `d_prio_mux` -0.6% (5/10), `v_assertions` +1.3% (3/10),
    the other rows -4.4% to +2.4%; four marked functions change code with
    no edited definition in reach, two through the assertion record's
    layout and two (`drain_region_queue`, `llg_ba_selected`) through the
    scheduler unit's inlining budget. Testbench pairs: 1.002x (4/6) and
    0.999x (1/4), with the same output.

### Shared assertion action bodies

- **Trade-off:** instance body sharing left out every root process spawned
  outside the startup tables, so each concurrent assertion's pass and fail
  action kept its own body, resume sites, descriptor and a reference store
  in its registration table, although the actions of a generate loop differ
  only in the iteration's values. In the synthetic design of 100,000
  generate blocks (one predicate assert with a fail action each, four
  shapes on three clock edges) they were a third of the model C, and the
  descriptors, three pointers each, were nearly all of its 300,557
  load-time relocations (6.4 MB of `.data.rel.ro` written at start).
- **Decision:**
  - The actions of registered assertions join sharing like startup roots;
    their class key also holds their resume sites and host flags, so a
    class has one descriptor. Its `llg_assertion_action_class_t`
    (descriptor, record array, stride, count) is one reference of a
    registration table however many of its members the table holds, and a
    row names its member record by index (`pass_member`, `fail_member`).
  - The runtime record of an assertion keeps the record pointer in its cold
    part; the record is repacked so it stays 512 bytes (8 lines), and the
    action spawns with the record in its root frame.
- **Evidence:** release `llg`, models built with 13 jobs and no compiler
  cache, one build and run each, generation in alternating runs on one CPU:
  - 10,000 assertions: model C 39.8 MB to 20.8 MB; build 30.5 s to 25.9 s
    without LTO and 47.1 s to 41.6 s with it; relocations 30,227 to 243;
    run peak RSS 25,456 kB to 21,744 kB without LTO (24,944 kB to 21,236 kB
    with it), the same output; generation 6.69-7.10 s against 6.53-7.08 s
    (tip faster 3/4) at 733 MB on both sides.
  - 100,000 assertions: model C 394.6 MB to 204.0 MB; build 359 s to 214 s
    without LTO (longest unit 132 s to 77 s) and 296 s to 210 s with it
    (link 259 s to 182 s); relocations 300,557 to 573 (`.rela.dyn` 7.2 MB
    to 14 kB); run peak RSS 200,676 kB to 184,180 kB without LTO (202,468 kB
    to 182,644 kB with it), the same output.

### Settled batch members

- **Trade-off:** with predicates evaluated per clock edge in line, the chunk
  functions still took 5.4% to 5.9% of the samples of `core` and of two
  larger testbenches around it, and 3.8% of `tb19`: every edge evaluated
  every member
  (517 to 560 on one edge), although 65% to 69% of the evaluations were
  vacuous successes and almost all others quiet passes, and well under 1%
  of the sampled signals they read changed in a time step. Half of a
  chunk's time was loading and testing those images.
- **Decision:**
  - A member settles on a quiet outcome (a vacuous success, a quiet `|->`
    pass, no attempt while `disable iff` holds) when every input the
    outcome depends on is one the runtime follows: a signal image, a dense
    array's cell image, or a history domain ticking on the member's own
    clock edge with no gate. The emitter records the inputs where it renders
    each sampled read (`SampledReads::begin_inputs`); any other read (a
    sparse array's sampled cells, a current value, an inlined call, a real,
    a future or queued value) keeps the outcome unsettled. The choice is
    static per predicate; nothing falls back at run time.
  - The chunk writes the outcome into the member's state byte
    (`LLG_ASSERTION_BATCH_SETTLED`, `..._VACUOUS`) and later edges count it
    without evaluating. The runtime clears it when a watched signal image
    differs at its Preponed sample (compared before the copy; those images
    leave the copy list), when a written cell is listed in a watched cell
    image, when a domain ticks within the window of samples its readers
    read, when the disable condition changes and on every other state
    change (controls, attempts). A chunk whose members with an edge have
    all settled is not called; its vacuous count is added from the state
    bytes. `LLG_CO_DEBUG` calls every chunk and aborts if a settled member
    would settle differently.
  - Memory: one 4-byte reader entry per member input, one 24-byte watch per
    watched image and 24 bytes per domain; no per-edge allocation.
- **Evidence:** release `llg` against its base, models built by `llg`
  itself, 5 rounds per row, base and tip alternating on one CPU, rows in
  parallel, the same output on every run:
  - `core` 1.131x paired (median 49.72 s to 42.76 s, best round 1.092x,
    5/5), `top` 1.106x (70.03 s to 62.08 s, 5/5), `greedy` 1.057x (270.4 s
    to 253.7 s, 5/5); `tb19` 1.032x paired and on its best round (3/5,
    median +0.8%, a perturbed row); a model without batched members
    1.005x (4/5).
  - The chunk functions are called on 24% to 35% of the batch edges; the
    concurrent assertion pass of `core` fell from 6.4% to 2.5% of the
    samples. Comparing the watched images costs more than copying them did
    (3.2% for the watched images against about 1.8% for the copy they
    left), which the skipped chunks repay several times over.
  - Model C +2.2% to +2.8% (442 to 1,537 input rows), text +0.5% to
    +0.8%, run peak RSS unchanged (14,080 kB at start on both sides).

### Followed history domains, watch pairs and the disable index

- **Trade-off:** after settled batch members, a history domain still
  evaluated its sample at every tick of its clock and copied it into its
  ring (5.9% of the samples of `tb19`), although 98.8% to 98.9% of the
  8.4M (`tb19`) and 16.2M (`core`) ticks sampled the value of the tick
  before; the Preponed compare of watched images chased a pointer per image
  (5.7% self in `tb19`); and a change of a `disable iff` condition walked
  every assertion of the model (622,636 visits for 1,202 changes in
  `core`), which grows with the model, not with the condition.
- **Decision:**
  - A domain whose sample is pure and reads only signal and dense cell
    images is followed: the watches and cell images of its inputs list it,
    and a change marks it stale. A tick of a domain that is not stale
    evaluates nothing (images are fixed within a time step); the history is
    a ring of runs of equal samples, so the tick extends the newest run with
    two stores, and `$past(e, k)` finds its run by a binary search by age.
    Every other domain starts a run per tick, as one sample per tick before.
    The choice is static per domain; nothing falls back at run time.
  - The watched images and their signals form a dense pair array compared
    in line for narrow values.
  - A disable condition's assertions are found through an index by the
    condition's address, so a change visits only the assertions it
    disables (scale test: 100K assertions, every 100th on one condition).
  - Not done: per-chunk clean counts (the batch edge, pass and clear each
    walk every member): 65% to 76% of the chunks were clean, but the
    measured gain was within noise (`core` -0.9%, `tb19` +0.6% median)
    for an extra state to keep in step with every write of a member's
    state byte. The Preponed copy of images no assertion reads and per-cell
    unsettling showed no share (`tb19` copies no plain image; `core`
    copies 2 per step and 0.1 cell changes per step).
  - Memory: 24 bytes more per domain and 8 per ring slot (the run tick
    numbers), 16 more per watch and cell image (its followed domains), one
    8-byte reader per followed domain input, one 16-byte pair per watched
    image, and per disable condition a 24-byte entry with 4 bytes per
    assertion it disables; no per-tick allocation.
- **Evidence:** release `llg` against its base (the dev head it was merged
  with), models built by `llg` itself, 5 rounds per row, base and tip
  alternating on one CPU, rows in parallel under the load of other jobs,
  the same output on every run: `tb19` -6.6% paired (5/5), `core` -4.2%
  paired in the quieter of two passes (5/5; -6.1% in the other, 4/5),
  `greedy` -1.1% paired (4/5), `top` ambiguous (+0.1% paired, -2.6% best
  round, 2/5; -9.5% paired in the noisier pass) and a model with no history
  domain -1.4% (4/5). Per item, `tb19`/`core`: followed domains
  -1.6%/-1.2%, watch pairs with the index -/-1.8% (`tb19` too noisy to
  tell), runs of samples -2.4%/+0.2% (noise).

### Fixed arrays above 2^27 cells: hashed cells

- **Trade-off:** fixed integral arrays now reach 2^44 cells. Up to 2^27 cells
  (`LLG_FIXED_PAGED_CELLS`) a written cell lives in a 64-cell page found
  through one or two table levels; above, either a third table level or the
  hash table of written cells. A third level keeps dense writes cheap but
  allocates a page and a directory for each scattered cell; the hash costs
  one 32-byte cell record per written cell wherever it lies.
- **Decision:** keep the hash above 2^27 cells, and hash a page of positions
  to consecutive buckets (`fixed_cell_slot`: the hash of `index >> 6` plus
  `index & 63`), so neighbouring cells share cache lines while strided ones
  still spread. No third page level.
- **Evidence:** `bit [1:0] m [R][C]` with 4M consecutive writes (dense), 256K
  writes at random positions, 256 clusters of 1,024 cells, then 2^20 random
  reads; median CPU seconds of 3 rounds on one pinned core, peak RSS in MB.
  Hash against a three-level table (A/B), outputs identical:

  | cells | pattern | hash s | 3 levels s | hash MB | 3 levels MB |
  | --- | --- | --- | --- | --- | --- |
  | 2^28 | dense | 2.73 | 0.60 | 233 | 103 |
  | 2^28 | random | 0.22 | 0.82 | 18 | 420 |
  | 2^28 | clusters | 0.22 | 0.10 | 18 | 11 |
  | 2^32 | dense | 2.91 | 0.59 | 233 | 103 |
  | 2^32 | random | 0.24 | 1.41 | 18 | 845 |
  | 2^32 | clusters | 0.19 | 0.11 | 18 | 12 |

  The table wins dense patterns by a bounded constant factor (2x against
  the page-local buckets below); the hash wins
  scattered ones by 24-48x in memory and 3.6-5.9x in time, and memory then
  follows the cells written, not the positions touched. Page-local buckets
  against the per-cell hash: dense 2.84 → 1.23 s (2^28), 2.78 → 1.20 s
  (2^30), 2.81 → 1.23 s (2^32); random and clusters within 0.81-1.07x (noise
  on 0.2 s runs); RSS unchanged.
- **Runs of equal cells:** reductions, comparisons of views or arrays with
  pending ranges, and `inside` walk `llg_fixed_runs_*` instead of every
  position: a map that does not read the index is evaluated once per run and
  folded `n` times in O(log n) (`llg_fold_repeat_to`). Copies, comparisons and
  two reductions of 2^30-cell arrays with a few written cells took 11-13 s
  cell by cell and now take milliseconds, at 13.8 MB peak RSS either way.

### Fixed arrays of values: pages of 16 on use

- **Trade-off:** a fixed array of strings, handles, records or containers
  above `LLG_VALUE_DENSE_CELLS` (4,096) elements keeps its 40-byte elements
  in pages of 16 (`LLG_VALUE_PAGE_SHIFT`) created by the first write, in a
  hash table of page numbers (`container/value_cells.c`); below, one dense
  allocation as before. An array costs the pages written, not its declared
  size, and whole copies and comparisons walk pages; every element access of
  a large array pays a hash lookup instead of one load.
- **Decision:** pages of 16 rather than 64, and a hash rather than page
  tables: scattered writes are the case storage on use exists for, and a page
  table sized by the array would cost memory per declared element again.
- **Evidence:** median CPU seconds of 3-9 alternating rounds on one core
  (load about 10 from other work), peak RSS. `dense_1m`: every element of
  2^20 strings written 4 times and read 8 times; `sparse_32`: 2^18 scattered
  writes and 2^20 scattered reads of 2^32 strings; `copy_1m`: 64 whole copies
  and comparisons of 2^20 strings with 1,024 written; `small_4k`: 4,096
  strings (dense in both).

  | case | allocated whole | pages of 16 | pages of 64 |
  | --- | --- | --- | --- |
  | `dense_1m` | 1.22 s, 74 MB | 1.54 s, 76 MB | 1.38 s, 76 MB |
  | `sparse_32` | fails (`SIM-031`, 160 GiB) | 0.96 s, 180 MB | 1.68 s, 660 MB |
  | `copy_1m` | 0.62 s, 82 MB | 0.019 s, 14 MB | 0.056 s, 14 MB |
  | `small_4k` | 0.192 s | 0.194 s | - |

  A model with 2^25 strings and 2^25 queues, three written, starts in
  0.002 s at 13.8 MB instead of 3.3 s at 2.6 GB. A fully written array
  above the dense limit runs about 25 % slower per access than one allocated
  whole; a one-entry cache of the last page found gained 6 % there and lost
  7 % on `sparse_32` and `copy_1m`, so it was not kept.

### Narrow trees without calls or branches

- **Trade-off:** Clang at -O0 gives every value live across a call or a
  branch a stack slot of its own at every site and shares none, and GCC and
  Clang at -O0 keep the slots of every block of a function. Narrow trees put
  such values in their test (a temporary's shape test and the slice tests of
  a wide leaf were calls inside the OR of the unknown words, and a run-time
  index's definedness joined it with `||`) and in their native expression (a
  conditional was `?:`, a slice of a wide leaf and a reduction XOR were
  calls), and the exact path of a bit select nested `sv4_to_index` in an
  argument: a function of 64 repeats of five narrow statements took 10,920
  bytes of frame against 840 for one repeat. Unoptimized models (`--no-opt`
  with the model built at -O0) must not grow a frame with the length of a
  body, and optimized models must not get slower.
- **Decision:** the test is one `LLG_NV_EXACT` per kind of term, joined by
  `||` in the `if`: the plain unknown words ORed, then each test that calls,
  then the definedness. On the compact backend a temporary's shape test, a
  wide leaf's slice and the parity are inline expressions, and a conditional
  selects by masks (`LLG_NV_MUX`); it names its selector twice, so a
  selector that holds a conditional is a tree of its own. The exact bit
  select takes a known constant index as its position and any other index as
  an operand (`sv4_bit_select_value`). The legacy backend keeps its calls
  ([evaluation](../src/sim/emit_c/evaluation.md)).
  - Not taken: the conditional as `?:` in the native expression. At -O3
    GCC 14 and Clang 19 compile a select of two loaded words either way to
    the same conditional move, while `?:` costs a slot pair per site at -O0.
- **Evidence:** `tests/fixtures/sim/stack_bounds/long_narrow_body.sv`
  (`body_short` one repeat, `body_long` 64): Clang -O0 680 bytes for both
  (840 and 10,920 before), GCC -O0 800 for both (816 and 816), -O3 576
  (GCC) and 504 (Clang) for both, with and without `--no-opt`; the wide
  fixture keeps its sizes. CPU time of alternating runs of a base without
  this change and without the pool layout above and of the tip with both,
  outputs identical, load 2.3 to 3.6: `tb22`
  1.00 times as fast, `tb28` 1.00, `tb21` 1.01, `tb19` 1.01
  (three pairs each). Perf rows, ten rounds each, plain (aligned):
  `prio_mux` +1.5% (-7.1%), `mul65.sv` +2.3% (+1.5%), `rtl_datapath.sv`
  wide +1.4% (+1.4%), narrow -0.9% (-1.4%), `wide_values` -1.3% (-0.6%),
  `scheduler.sv` ten-times -3.1% (-1.3%), `cpu` -1.1% (+0.7%), `uart` +0.7%
  (-0.5%); the other rows move by -0.9% to +0.2%. The two wide rows keep
  about 1.5% of their T4 gain (-40% and -55%) in every pass: a model with
  only the runtime swapped measured the same, and putting the wide take and
  give back in line recovered none of it.

### Code placement of the runtime

- **Trade-off:** without a rule, the linker lays the runtime out in the
  compiler's emission order and the archive's pull order, so any runtime
  change moves code it does not touch; `d_prio_mux` moved by 6-11% with
  changes that left its executed code alone. Fixing the place costs
  padding that never runs (`.text` +8.8 KB in every perf row and testbench
  model, 0.2-0.4%), one test link per configure, and a 1-2% loss on
  `d_prio_mux` against the present dev layout, which happens to suit it.
- **Decision:** [code placement](../src/sim/rt/readme.md#code-placement):
  marks that change no code, the scheduler unit with one section per
  function, and a linker script generated from the marks.
- **Evidence** (perf rows, ten rounds per pair on one pinned core, median
  change and rounds the second build won):
  - A section attribute is not neutral: compiled with `section` marks, 240
    of the scheduler unit's 1,676 functions changed size, because GCC
    neither splits (`.part`) nor partitions (`.cold`) a function in a named
    section and the unit's inlining shifts. `-ffunction-sections` changes no
    instruction (streams compared without nops and relocations). So the
    first version's 1-2% on the `v_` rows came at least partly from changed
    code; its cause was not established.
  - `d_prio_mux` follows where its functions lie within cache lines: the
    dev code with the marked functions packed at their 16-byte alignment
    +10.3%, packed on 64-byte lines +1.8%, one section per function in the
    old order +5.5%, the whole runtime moved by 1,024 bytes -0.9%.
  - Against dev, plain: `d_prio_mux` +2.1% (2/10), `c_wide_values` +3.8%
    (3/10; spreads 8-10%, and +0.4% at ten times the rounds, so a fixed
    cost of the run), `c_many_registers` +0.9%, `c_tasks` +0.7%;
    `c_zero_delay` -4.1%, `v_containers` -2.2%, `d_gen16` -1.2%,
    `v_assertions` -1.1%, `v_rtl_wide` -1.0%, the rest within 0.7%. With
    `-falign-functions=64`: `d_prio_mux` -3.3% (8/10), `c_wide_values`
    +2.2%, `v_assertions` +1.2%, `v_rtl_narrow` +6.6% (1/10, its spread 20%,
    min -2.3%), the rest within 1.0%. Outputs identical on all rows.
  - Stability: two branches held for this row, measured on dev and on the
    placement: the NBA record pool `d_prio_mux` +8.2% (0/10) and +2.2%
    (1/10), the select-plan pointer ABI +6.5% (0/10) and +1.7% (2/10), with
    their gains elsewhere kept (`v_scheduler` -5.9% and -2.7%). Both change
    functions the row runs. Of the row's 20 most-sampled functions, each
    moved all 20 on dev and 9 with the placement, by whole lines, and the
    model's code none. Two synthetic changes elsewhere in the scheduler unit
    still cost +2.8% and +2.2%: both make GCC inline one more call into
    `sig_write_at` (the unit is at GCC's `inline-unit-growth` budget, so
    its size decides marginal inlines), while the same 64-byte shift of the
    functions behind it without that code change costs +0.8% (4/10).
- **Not taken:** section attributes (above); `-falign-loops=32` or `64` on
  the scheduler unit (`d_prio_mux` +2.2% either way, `.text` +24-49 KB);
  `--param inline-unit-growth=1000` on the scheduler unit, which makes the
  synthetic changes change only their own function but costs
  `c_many_masked` +3.9% and `c_zero_delay` +2.3% and 130 KB of `.text` (a
  choice for later); the first version's block of section-attributed
  functions with out-of-line warm entries.
- **Left open:** the inlining budget above, the data layout (fields of `g`)
  and the function order inside the runtime units other than the scheduler.

### Committed nonblocking records in a trimmed pool

- **Trade-off:** an update without a static shadow (a variable or a cell of a
  large array with several writers, a selected write of a shared vector, a
  delayed update) took its record from `calloc` at issue and gave it to `free`
  at commit. A pool that keeps the records it once needed avoids both, but
  memory may stay allocated only while it is used: a pool that never returns
  records keeps a burst's records (an array written at time zero) for the
  whole run, and the allocator would otherwise reuse that memory. A burst of
  100,000 updates followed by 100,000 class objects peaks 12.4 MB (25%) higher
  when the records are kept than when they are freed. An earlier pool bounded
  by a count (4,096 records of 264 bytes) cost peak RSS on the register corpus
  (rejected below).
- **Decision:** a committed record, its payload and value released, goes on
  one free list (`nba_give`; `nba_take` serves the next update). The pool keeps
  the fewest records it held since its trim window of `LLG_NBA_POOL_TRIM_STEPS`
  (64) time steps began; when the window ends (`nba_pool_step`, at each time
  advance) it frees that many, which stayed idle the whole window
  (`nba_pool_trim`). So the records, open and pooled, never outnumber the most
  open at once within the current and the previous window, a burst's records
  go back to the allocator two windows after it, and a run whose demand
  repeats allocates nothing after its first window. Records keep no value
  words: the wide rows gained nothing from kept words when they were measured
  (wide values by their words, above), and kept words would tie the pool's
  memory to the widest value a record once held. Take and give are out of
  line (`LLG_NOINLINE`, placed as hot functions) and the trim is cold and
  outlying: inlined into every update entry point, the take changed the
  inlining of 108 other runtime functions and the wide corpus row ran 3%
  slower. The cost: one counter per
  time step, one comparison per pooled take, and a record no longer needed is
  freed when its window ends, cold (a burst of 100,000 records that is never
  reused: +4% of a 23 ms run).
- **Evidence:** CPU time of alternating base and tip runs on one CPU, ten
  rounds per row, outputs identical, at load 7 to 11 from work outside the
  runs; plain (with `-falign-functions=64`): `scheduler.sv` -5.7% (-5.8%), its
  ten-times row -6.7% (-5.9%), the masked corpus row -5.0% (-1.0%), the
  register corpus row -2.7% (-1.3%), 100,000 updated targets in every step
  -28.6% (-28.8%), one burst of 100,000 never reused +4.1% (+3.6%). The
  other rows open no record: -2.0% to +1.7% plain, -0.5% to +3.1% aligned
  (`comb.sv` +1.7% plain; `rtl_datapath` narrow +1.6% and `gen64_proto`
  +3.1% aligned, the latter's min-sample ratio -2.1%). `prio_mux` +11.5%
  (-1.5%): it opens no record and its time-step
  counter is not the cause (+11.9% without it); the same code before the
  latest base merge measured +0.1%, and with only the pool's 32 bytes of
  static data added to the base it measured +0.8%, so the plain build moves
  with where the linked model's code lands. With the code placement of the
  runtime (above) on both sides, ten rounds per row, plain, rows in
  parallel at load 6 to 25: `scheduler.sv` -7.8% (10/10), its ten-times row
  -11.0% (10/10), the masked corpus row -3.9% (9/10), `prio_mux` -0.1%
  (5/10, min-sample ratio +3.2%); above +1.5% only rows that open no record
  and have spreads of 5-17% (`testbench_tasks.sv` +3.6%, `fifo.sv` +3.1%,
  `rtl_datapath` wide +2.1%, each 3/10), whose only changed hot code is the
  time-step counter in `llg_rt_run` (the hot functions placed after the
  take and give move by whole lines). Three clocked design
  testbenches, ten alternating pairs (five for the third) at load 7 to 26,
  same outputs: 0.989x, 0.993x and 1.029x paired (min-sample ratios 0.982x,
  1.002x, 1.004x); their pools held at most 2, 16 and 8 records.
  Peak RSS (maximum of the timed runs): every row and synthetic within one
  256 kB step of the base; over the 33 design testbenches that run under a
  minute, three runs each, every maximum within one step. Ten runs of the
  five that moved by about a step: two maxima one step above the base, in one
  and three runs of ten, with equal medians; the means moved by -26 to
  +51 kB, the most on a testbench that opens no record, and the largest pool
  among them held 340 records (43 kB).

### Unchanged nonblocking updates take no place

- **Trade-off:** a shadowed update that left its target as it was held
  nothing (cheaper stores, above) but still took a sequence number, which
  the shadow kept so that a later update of the batch that changed the
  target was written where that first update would have been: a static
  batch-order record, a late list that the commit sorted, and a batch end
  in every time slot. Counted over the 38 design testbenches, 49.3 G
  updates of `tb01` and 4.49 G of `tb08` took such a number (more than
  1 G in 8 of them); the late list held 2,173,499 and 218,519 of their
  updates, and 19 testbenches never used it. IEEE 1800-2009 makes an update
  that changes nothing no update event (4.3) and leaves the order of the
  events of one time slot open (4.7, 4.9.4), so the number served only the
  previous order of wakes.
- **Decision:** user decision G1: an update that changes nothing takes no
  place, and the first update of a batch that changes the target takes its
  own sequence number, as its queued record would (T1-D18; the rule is
  stated with the static shadows, above). A held shadow is one with a link
  (`next`), the held shadows form one list in issue order, which the commit
  merges with the records, and the sequence counter is the scheduler's.
  The model passes the target's address with the shadow
  (`llg_nba_shadow_v`, `llg_nba_element_shadow_v`), so the unchanged test
  loads no address from the shadow. Models with per-write observers have
  no shadows and their records already took their own numbers; they do not
  change. No per-target tunable.
- **Evidence:** generated C changes only where a model has a narrow
  shadowed update (104 of 3,406 fixtures that build), and over the fixtures
  that use shadows (139, with the order cases) in the default, `--no-opt`,
  `--vpi`, `--wave` and `--wave-deltas` modes only the three order cases of
  T1-D18 print differently; a width sweep (1 to 300 bits) gives the same
  output with and without shadows. The design testbenches and the perf rows
  print the same. CPU time of alternating base and tip runs (5 rounds, 3
  for `tb01`), each testbench on its own CPU, rows in parallel on
  others, load 4 to 16: `tb08` 47.7 -> 40.3 s (1.18x, 5/5), `tb01`
  1.15x (paired 1.19x, 3/3), `tb09` 1.12x, the three
  core testbenches 1.08x to 1.12x (paired 1.11x to 1.14x), `tb04`
  1.10x, all 5/5, and `tb19` 0.98x on medians, 1.03x paired
  (4/5). Perf rows (12 of the 19 have shadows), beside the eight testbench
  runs: -6.2% to +7.8% (spreads up to 44%), `rtl_datapath.sv` (narrow)
  -5.8% (5/5), `prio_mux.sv` -6.2% and the 2,000-register corpus row -4.8%;
  the nine above +1.5% (`comb.sv`, `cpu.sv`, `fifo.sv`, `uart.sv`,
  `gen16_proto.sv`, `assertions.sv` and the wide, task and masked corpus
  rows, four of them without a shadow), five more rounds each on separate
  physical cores: -3.5% to +0.4%. Peak RSS: the median of every testbench
  within 64 kB of the base, every row within one 256 kB step.

### Direct row links for static storage; array cells as member outputs

- **Trade-off:** every published write found its storage's wait-source row
  in the address index: a filter test, then a hash probe for storage with a
  row (`wait_source_find`, 2.1% of `tb03` and 1.5% of `tb01`, and 31% of a
  synthetic ring whose links are continuous assignments into unpacked-array
  cells). A link beside each storage needs memory per storage, and the
  storage the runtime allocates (automatic, dynamic, class storage) has no
  place known in advance. Separately, a combinational member that stored
  an array cell at a constant index declared no outputs, so each of its
  stores took the ordinary write: a row lookup, a change record and a walk
  of the row's waiters.
- **Decision:** the model notes the extents of its static storage first in
  its storage defaults (`llg_storage_span`); the row of a key inside their
  envelope sits in that key's slot (one per 8 bytes) of a page table whose
  pages of 64 slots are made when their first row is linked and kept until
  the end of the run, so a lookup is a subtraction, a bounds test and two
  loads, without a probe, and slots take memory only where rows are. The
  slot is set where the row is created and cleared where it is freed, so a
  linked storage never reaches the index; the index and its filter keep the
  rows of every other key. A member stores a dense packed cell of model
  storage that it selects at a constant index as its output, through the
  cell's own address. No per-target tunable.
- **Evidence:** the profiles (997 Hz) show no index lookups left on `tb03` and
  `tb01`, `wait_source_find` 2.12% -> 0.62% and 1.52% -> 1.04%, and the
  publication share of `tb03` 7.6% -> 6.3%. CPU time of five alternating
  rounds each, on a host loaded by other work (load 5 to 10, base `tb03`
  runs 213 to 288 s): `tb03` 0.97x median (0.99 paired, 2/5), `tb01` 1.02x
  (0.99 paired, 2/5), `tb19` 1.03x (5/5); the expected 1.3% is inside that
  noise. A synthetic ring of 4,096 clocked cells with four continuous
  assignment levels between neighbours through an unpacked array, 5,000
  cycles: 45.2 -> 20.3 s (2.2x, 5/5); with 1,024 cells and 20,000 cycles
  13.5 -> 7.5 s (1.8x, 5/5). Most of what remains there is the clock input
  copy of each cell, which a per-cell clock domain waits on. Outputs are the
  same on the 38 design testbenches, the perf rows and 1,184 fixtures in the
  default, `--no-opt`, `--vpi` and `--wave` modes. Perf rows: -7.9% to
  +2.8% on medians; the four above +1.5% ran five more rounds: three within
  0.5% or faster, `scheduler.sv` ten times +5.6% and +2.9% (1/5 and 2/5
  wins, spreads 13% to 28%), ambiguous. Peak RSS: `tb03` +0.4 MB (0.4%),
  `tb01` +0.25 MB (0.2%), the rows unchanged.

### Narrow change records in their rows; wide plain commits

- **Trade-off:** the first deferred write of a turn to a storage opened a
  full change record (`llg_change_t`, from a pool) with its
  value before, a cursor in the row, a serial and the fields bound markers,
  contents markers, late cells and watches need, and the check closed and
  returned it. In `tb01`, `tb03` and `tb08` most records are of packed
  values of at most 64 bits whose row has only waiters and the members'
  fanout. Separately, a nonblocking commit into a row only members read was
  a plain store only up to 64 bits; a wider value took the ordinary write
  and a record (56.7 million of the 59 million wide records of `tb03`).
- **Decision:** such a storage's row keeps a narrow record of one 64-byte
  line from its first record until the row is freed
  (`llg_change_narrow_t`, "Narrow records" in `dependencies.c`, blocks of
  64 lines, memory on use). A deferred write stores the value's two words,
  a serial and the cursor and appends a tagged entry to the turn's list;
  the check settles it with the same cursor and serial as a packed
  record's check (`sig_settle`), so edges, waits, the members' marks,
  sampled values, clocking and waves see the same values and order. Bound
  or contents markers, late cells, write walkers, value watches (VPI
  value-change callbacks) and a rowless record to move keep the full
  record; a marker bound, an array marked or a watch added while narrow
  records are open turns them into full records in place, keeping their
  position, serial and value before, so a subscriber added in the turn
  sees what it saw before. The commit into a row only members read is a
  plain store at any width under the plain-store rule. No per-target
  tunable.
  - Not taken: dropping the before-image when no subscriber needs an edge:
    every row with waiters still needs the value before to tell a change
    from a write undone in the turn (T1-D11), so the record keeps it.
  - Open: `tb01` writes 111 million times per run through bound markers and
    rowless storage (marker rows only members read); those keep full
    records.
- **Evidence:** CPU time of alternating rounds on one CPU per row, base the
  dev head it merges (load 4 to 10), five rounds, ten for the gate rows and
  every row above +1.5%: `tb03` 1.04x (5/5), `tb01` 1.02x (8/10, minima
  1.03x), `tb08` 1.04x (8/10), `tb19` 0.99x (2/5). Profiles (997 Hz) before
  the last dev merge: the publication share of `tb03` 9.8% -> 6.7%, `tb08`
  10.6% -> 9.1%, `tb01` 11.9% -> 11.4%. Outputs are the same on the 38
  design testbenches (also with `LLG_CO_DEBUG`), the perf rows and 240
  fixtures in the default, `--no-opt`, `--vpi` and `--wave` modes. Perf
  rows: `v_rtl_wide` -29% (5/5) and `c_many_registers` -18% (5/5);
  `d_prio_mux` +3.1% after ten rounds (2/10 wins, 33 ms runs), ambiguous;
  the other millisecond rows move within their spread. Peak RSS: `tb01`
  -0.2%, `tb03` +0.1%, the rows unchanged or one 256 kB step.

### Member marks from rank rings and fanouts that carry their first reader

- **Trade-off:** a write to storage that combinational members read walks
  its fanout: for each reader the bits it reads, the writer, the member's
  state and, for an idle member, the queue of its rank. Profiles (997 Hz,
  leaf lines) put the walk at 15.8% of the samples of `tb08`, 14.7% of
  `tb03`, 12.3% of `tb01` and 7.6% of `tb02`. Its largest part was the
  enqueue (26% to 35% of the walk): the member's rank from its link, the
  rank's head and tail, and a store into the previous tail's link, a line
  of its own. Then the reader table (about 20%), the call of a walk for an
  output no member reads (22% to 40% of the member stores), the state test,
  and in `tb08` the readers of clock domain members, which compared the
  bits of every reader with a general word loop (5% of its samples).
  A routine per storage generated with its readers would remove only the
  table loads: it costs code for every storage with readers (6,453 in
  `tb03`), an indirect call per write instead of the loop, and instance
  bodies that share code would still need a table per instance, as code
  that does not share them grows by an order of magnitude
  ([combinational members](#combinational-members)).
- **Decision:** each rank's queue is a ring of slots with room for every
  member of the rank (a power of two; a member is queued once), so a mark
  appends to the ring and a take reads the next slot, and both read the
  counts before the slot is written (a slot may alias them). Each reader
  names its member's rank. A fanout fills one 64-byte line and carries a
  copy of its first reader, so a write with one reader reads no reader
  table; the count test of a fanout without readers is in line in the
  stores and the walk out of line. The readers of clock domain members of a
  value of at most 64 bits test their bits against one word of changed
  bits. The members' state keeps its size, so no field of the runtime's
  context behind it moves: the fanouts' block keeps its address in the
  slack in front of them. The order of marks is the same (T1-D15, T1-D17).
  No tunable.
- **Evidence:** CPU time of alternating base and tip runs, base the dev head
  it builds on, with the plain net stores below, one row per physical core
  while other work loaded the host (load 3 to 18; rounds of the same row
  spread by up to 5%). First form, whose state was 8 bytes larger: `tb03`
  1.12x (4/5 wins), `tb08` 1.06x (3/5), `tb01` 0.98x (1/5); `-g` profiles of
  `tb01` on idle cores gave the walk 11% fewer samples but the settle pass
  40% and the clock domain turns 20% more, as every field of the runtime's
  context behind the state had moved. With the size kept (as built): `tb01`
  1.01x (8/10 wins), `tb03` 1.02x (4/5), `tb08` 1.00x by median (8/10
  wins), `tb02` 1.02x (4/5), `tb04` 0.94x (2/5, at load 18); three rounds on
  idle cores gave `tb03` 1.07x and `tb01` 1.02x. A hint at the next member's
  slot in the settle pass gained nothing (`tb03` 1.07x with and without it,
  `tb01` 1.00x with it and 1.02x without) and was dropped. Outputs are the
  same on the 38 design testbenches (base, tip and `LLG_CO_DEBUG`) and 371
  fixtures in the default, `--no-opt`, `--vpi` and `--wave` modes. Peak
  RSS: `tb02` +1.6% (16-byte readers, 64-byte fanouts), the others within
  0.5%. Perf rows: `v_scheduler_x10` +2.1%
  (0/10 wins) in the first form and +1.1% as built, a row without members
  (placement of the hot code); `v_assertions_x100` -9.7% (5/5), `d_prio_mux`
  -4.1% (4/5); the other rows within their spread.

### Plain net stores inside the net without the window

- **Trade-off:** a driver's store into a plain group clips its bits to the
  net (`llg_nv_window`, 11.5.1) at every write, although almost every
  driver names bits the emitter knows to lie inside the net: in `tb03` 78
  of 86 store sites (the rest are wider than 64 bits), at a literal or a
  per-instance record field of a shared body. The window took 0.9% of the
  samples of `tb03` and the descriptor entry, a call around the words
  entry, 1.2%. Storing such parts in line in the generated code, with the
  change test and a masked store, would repeat at every site the
  plain-store rule, the marks of the readers of the changed bits, the
  alias refresh and the publication the runtime entry holds once.
- **Decision:** a store of at most 64 bits at a known position inside the
  net takes `llg_net_store_in_v` or `llg_net_store_in` (the descriptor
  form), which mask the words to the part and store without the window;
  the others keep `llg_net_store_bits_v` and `llg_net_store_bits`. Both
  pairs share one body in line (`net_store_inside`), and `LLG_CO_DEBUG`
  checks the position. Groups with several drivers or strengths keep their
  resolution; instance bodies share the low bit as before.
- **Evidence:** measured with the member marks above (`tb03`, the design
  with plain net stores on its path: 1.02x to 1.12x over three passes).
  Profiles of `tb03` put the window at 0.9% and the descriptor entry at 1.2%
  of the samples before. The generated C of 182 fixtures changes (the entry
  names), with the same outputs in all four modes; executables grow by 4 kB
  (the inside entries in the runtime). Model build time over two
  alternating rounds without the compiler cache (load 7 to 12): `tb03` 77.6
  and 68.4 s base, 74.5 and 70.9 s tip; `tb01` 6.4 and 5.4 s base, 7.8 and
  5.4 s tip.

## Rejected or deferred

| Option | Effect | Decision |
| --- | --- | --- |
| Shared prologue/epilogue helpers for all coroutines | Compile +25% on the capacity model, flat elsewhere; `tasks` simulation +3.6% (within spread) | Rejected |
| Shared resume dispatch through continuation functions | An indirect transfer per resume; compile +4% | Rejected |
| Non-inlined await-result helper | A call after every arm; compile change within noise | Rejected |
| Liveness-based frame narrowing beyond scope narrowing | Moves 9–58% of frame fields; compile flat (`continuous_contexts` 29.6 → 30.0 s) | Rejected |
| One model-wide descriptor array | GCC 12× slower (identical-code folding over the constant graph); simulation flat | Rejected |
| Bounded descriptor arrays; interning equal site tables | 18–59% smaller C; simulation flat; compile flat to +67% (`many-registers-10k`) | Deferred: size alone is not a goal. Shared body classes now have one descriptor each (see per-instance netlist data), which compiles faster |
| Inline cancellation flag instead of `llg_activation_cancelled` | At most 0.2% of samples after selective cancellation checks | Rejected |
| Computed-goto resume dispatch (GNU C) | Dispatch lines take 0–0.05% of samples; adds a compiler-specific path | Rejected |
| Split process identity from frames | Frees large finished frames early, but finished frames are 16 B each in the corpus (0.2% of peak RSS); costs an extra allocation per live process | Deferred |
| Coroutine chain record 48 → 40 B | Saves 8 B per process, no speed gain; changes every runtime service signature and the coroutine ABI | Deferred until another ABI change |
| Pool of committed nonblocking update records (at most 4,096 of 264 B) | Implemented and measured: 8-16% fewer instructions on clocked testbenches (2,276 updates per clock edge in one), but the pool keeps memory that the allocator otherwise reuses between commits: peak RSS +9% on the 2,000-register corpus row, +5% and +7% at 1,000 and 4,000 registers | Rejected. Updates of single-writer packed variables and of the cells of small single-writer arrays now need no record and the record is 120 B (static nonblocking shadows, above). A pool trimmed by time window replaced it (committed nonblocking records in a trimmed pool, above) |
| One allocation for a heap value scope's node and cells | As good as the scope cache for scopes opened one at a time; a burst of scopes of 160 B and more leaves the allocator's fast bins: +3.6% instructions on the 2,000-register corpus row | Rejected for cells (the cache replaced it); kept for native objects |
| Leaf-process fast path (`always @(sens)` bodies entered without generic dispatch, cached re-arm) | Implemented and measured: −1.1 to +0.3% on designs with leaf processes, all within noise; dispatch, marks and re-arm were each under 1% of samples. Adds a second process emission form, 8 B per waiter source row and about 1 KiB of runtime code | Rejected |
| Nonblocking shadow commits through the plain-store rule of combinational members (every shadow target given a fanout; commit order kept by publishing while a record of the commit is open) | Implemented and measured: of 48.5 M shadow commits of an `tb28` run 49% became plain stores, but 92% of those wrote an unchanged value, which the ordinary write already returned from early; with fanouts only for targets members read, 5% were plain. `tb28` within the A/A spread of the host (3 pairs), `tb19` flat; peak RSS +768 kB (+4%) on `tb28` and +512 kB on `tb19` from a wait-source row and a fanout per shadow target | Rejected |
| Blocking stores to frame cells (`llg_ba_local`) inlined into generated code | The call takes 6.3 to 6.9% of the samples of `tb08`, but its body is already minimal; inlining needs the region state and the `accept_on`/`reject_on` check exported to models | Not taken for every body: widens the runtime/model interface. Bodies whose region is known statically store in line without it ("Locals of Active-only bodies as C values") |
| A third page level above 2^27 cells (2^36 cells in all) | Dense writes 2x faster than the page-local hash (4.5x than a per-cell hash), scattered writes 3.6-5.9x slower and 24-48x more memory (a page and a directory per scattered cell) | Rejected: memory follows the cells written (Fixed arrays above 2^27 cells, above) |
| Clock domain members as plain functions called by their domain's turn (no coroutine, arm or suspension per member) | Domain turns are 2.7% of the samples of `tb08` and their arms 0.8%, 1.3% of `tb28` in all; a member still needs its own process record for its random stream, name and step budget | Taken without a second function form (simb-clocked, Clock domains above): a member keeps its coroutine and record, and its turn is one resume of its body with no arm, status change or waiter |
