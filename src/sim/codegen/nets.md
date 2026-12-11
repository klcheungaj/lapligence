# Lowering: nets and procedural drivers

Inout collapse: `lowering.rs` module docs. A standalone `wire`/`tri`/`logic`
net that only an input or output port drives is deferred by
`build_wired_net_groups` and, when it can merge with its source, gets no group:
it aliases the source's storage (`nets/port_sinks.rs`, A21-D2; links contract
in [processes](processes.md)). A standalone `wire`/`tri`/`uwire`/`logic` net
whose one driver site is a strong, undelayed continuous assignment to the whole
net gets no group either: it stays plain storage that its assignment writes like
a variable, and a port sink of it aliases that storage (`nets/plain_nets.rs`:
guards, and the nets a lowering finds and lowers again as resolved, in its
module docs). A group that remains, once every body is lowered, whose every
bit has exactly one strong, undelayed driver and nothing that reads its drivers
or strengths is plain (`plain_groups.rs`, SB-D6: `IrNetGroup::plain`): it keeps
its `llg_net_t`, views and readers, its drivers store into the resolved value
(no driver slot, resolution or deferral), and the emitter lays it out with no
driver. Its module docs list what keeps the slots; every write that is no
driver site's own (a force, release, clocking drive, also through a virtual
interface, in any body) comes from the storage reference walk
(`opt::walk_storage_references`). A plain group that is exactly one cell of a net array (a cell a port
merges bit by bit, or one continuous assignment drives) keeps its value in
that cell (`plain_groups/cells.rs`): the cell's signal becomes the variable
stored there, the group's driver slots, views and their port sinks alias it,
the storage names the IR holds as text are renamed
(`opt::walk_storage_names_mut`), and the group has no `llg_net_t`, view or
array alias, so its driver is a member's store into the cell. A whole input/output connection between two
nets whose sink has another driver or a type of its own joins the inout union
before the type plan (`nets/port_merges.rs`, A21-D4): it is a port edge of
`port_batch` (without the codegen dissimilar-type warning, which the frontend
already gives), the port is no structural driver site, and it emits no link.
A port whose actual is a constant select, net-array element or concatenation
of nets joins the bit-level union instead, bit by bit (A21-D5), also where a
copy would be exact: its formal becomes a one-run net alias view, a table row
without storage (`IrSignal::net_view_part`), which is smaller and faster than
the copy's net and link. Member slots of a bit-level group are silent
(`IrNetGroup::silent_slots`: no write targets them) while every view reading
the group is a one-run view of it alone, so a group with one source resolves
at once like the source's own net; a view spanning several groups keeps their
multi-driver deferral (S2-D11). A whole port
touching a net of the bit-level union merges too, since a storage alias
cannot name it. `net_cells.rs` connects the cells such a port always merges
with (`input_merge_cells`), and merged ports are no partition or net-array
cell sources. Models that keep the VPI catalog merge the same nets and alias
a sink only onto a source net (A21-D6: a put on a sink must not reach a
variable); `--vpi-port-delays` (`CodegenOptions::vpi_port_delays`) turns
every alias and merge off so each port keeps a net of its own for VPI port
delays. Delays reserved for VPI applications alone (`reserve_vpi_delays`)
keep no link; a design that reads SDF does (`Codegen::reads_sdf`).
Other input/output links feeding a group retain their own structural driver
sites.
Resolve net-type/delay selection through `net_collapse`/`port_net_types` before
storage union; same-net-type alias checks precede more permissive port rules.
Parent connections precede descendants, and each hierarchy depth collapses as
one `port_batch` against pre-batch types, so instance/port order never selects
a type: winners reduce to the non-dominated set, a warning-only tie takes the
first Table 23-1 column with a located warning, and every winning declaration
of that type owns the delay. A uwire in a collapsed network keeps one
structural driver per bit network (`note_uwire_drivers`, conservative for
unmapped targets); the frontend patch stops counting the inout connection
itself as a uwire driver, for each uwire operand of a concatenated actual and
for the internal net of an `inout uwire` formal.
Whole connections keep declaration-level metadata; selected connections map
physical electrical bits. Reject incompatible/non-net members and unsupported
resolution/sensitivity, never recover an unresolved driver from source text.

Give continuous/declaration/gate sites deterministic independent contribution slots,
sized at elaboration without a fixed driver ceiling. Selected contributions restart
from Z each evaluation. A clocking output or inout owns one strong slot on each net
its signal or bound expression names (SV 14.16); its synchronous drives write only
the bits the expression and the drive's select name, merging into the slot's
previous value, and bits that port merges share reach their group through the
net-alias bindings. Synthetic slots have no waveform names; reads/dependencies
observe resolved cells only. Wire/wired/pull/supply resolution retains both
strength endpoints of X; a known drive wins only when stronger than every opposite
possibility. High-Z adds no drive. Wired-AND 0 and wired-OR 1 dominate X; all-Z
sources resolve Z unless a default source applies. Pull/supply defaults are
strength-bearing, not unconditional values. Preserve scalar strengths; explicit
vector (including selected-bit) and supply-net continuous strengths reject; gate
instance-array strengths stay legal. Enable gates split into a
strength0-only and a strength1-only slot so an unknown enable drives L/H; a delayed
one schedules both as one `IrStmt::InertialEnable` driver with the delay of the
combined output (T1-D1), so the net never shows a value between the halves; a
plain scalar net with that pair alone takes a known output without a resolution
(`enable_pair_alone`), which saves most of the second slot's time. An omitted input
under `unconnected_drive` is a pull-strength slot of its port on every net or
net-array formal (variables receive the value only); input net-array links and
gate outputs on net-array cells publish through their port/gate cell slots.
`%v` on a net, its constant projections, aliases or net-array cells reads a lazily
created strength-view signal (`collection/strength_views.rs`); a dynamic bit or
indexed part-select of a vector net reads the view bytes its lowered offset selects,
StX past the net (T1-D12). A converting port between nets whose sink a strength
reader names is recorded, and a second lowering joins the bits both sides have
(`nets/port_merges.rs`, T1-D13); monitors depend on
that view, so strength-only changes reach them without waking value readers. An
event control naming a net, an implicit event list, `wait` and `$monitor` also watch
the views of the bits they name (T1-D8), only on groups `note_strength_nets` marks
(a non-strong slot, `tri0`/`tri1`, a switch terminal), so strong nets get no view; a
`$monitor` view is a trailing argument no conversion prints. Reject trireg before storage collection,
including undriven arrays, and dynamic net selectors. Keep disjoint constant
uwire selections legal; overlapping drivers reject.

Combinational UDP instances lower scalar input expressions directly into
`UdpEval` (no per-evaluation input locals) and intern each definition once per
model through a hash of its typed rows. Terminals select from larger objects
through the ordinary expression/lvalue paths; a bit select of a computed value
(operator, conditional, cast or slice) is numbered by that value's own packed
type, as Slang's instance-array slicing requires. Vector or aggregate terminals
of a single instance reject.

Pass switches (`collection/switches.rs`) lower each terminal to one net-group
bit (through inout collapse and true aliases; `Db::primitive_array_position`
selects an array element's bit, since Slang binds bidirectional terminals
whole). An undelayed control that is one bit of a packed net or variable
(`path_terminal`) becomes an `IrSwitchControl` row the runtime watches, so
arrays of switches emit no process per switch; any other controlled switch
gets a hidden process issuing `IrStmt::SwitchControl` with its normalized
control (a delayed control goes through an inertial shadow signal that starts
X). Terminals keep their
never-written structural driver slot. `finish_switch_network` numbers the
nodes of each statically connected network contiguously; wired-logic member
nets, wide terminals and SDF-annotated switches reject with their location.

Sequential UDP instances lower to one `UdpStep` at the start of the
continuous gate body followed by the shared publication of `UdpState`; each
instance owns one `IrModel::udp_states` record, so instance-array elements
keep independent states. The definition's typed rows come from the Db
(`core::db::UdpTable`, located rows); a row the IR cannot represent fails
with its source location. The initial value is published at time zero
without the instance delay: lowering sets `delayed_driver_start` so the
delayed driver starts at the initial value instead of X (S2-D4), and the
first step runs at time zero with every prior input X (decision S3-D4).

`collection/net_partition.rs` forms maximal affine runs of canonical electrical
roots for fixed arrays and selected/aliased scalar or vector nets. Adjacent
positions must have the same declared members, structural source/terminal sites,
force/release membership and resolved net type/delay owners; each member and
source offset advances by one. Reversed/permuted or opaque projections retain
bit groups. A run is also shared across columns whose members differ (a vector
split bit by bit by selected ports or inouts, or aliased in pieces): some member
continues affinely, some member starts or ends, and every member and source
terminal covers one contiguous affine range of the run; it stops at
`MAX_SHARED_RUN_SLOT_BITS` (slots times width). Columns are ordered by their bit
on the widest member, so a split vector's columns are adjacent. A source that
covers a contiguous ascending part of a wider group writes only that part of its
slot (`alias_driver_assignments`, an `IrLhs::Part` of the driver; delayed ones
start X on those bits only, and their inertial record keeps only those bits),
and instance-shared bodies take the part bounds as record operands. A source
with one such contribution selects it from its value directly
(`publish_alias_drivers`), without a per-evaluation local. Include driver ranges before partitioning, and extend that source
inventory for new topology forms. Ordinary whole vector groups already resolve
word-parallel and retain their existing path. Keep per-bit declared-view bindings
with a group-bit offset (the emitter renders consecutive bits as one run-length
alias part); electrical width must never change an HDL storage shape.
Whole net-array inout ports, rows and slices union each formal cell with its
left-to-left actual cell (`net_array_inout_pairs`) in both storage and type plans.
`collection/net_cells.rs` classifies cells before that: a cell joins the
bit-level path only when a structural source, true alias, selected inout
connection or force/release target reaches it or a whole-array inout peer of
it; a new topology form must be added to its inventory too, and publication
rejects a driver reaching an unclassified cell.
Contribution projection gathers contiguous RHS runs with part selects and Z runs,
then concatenates only disconnected runs. Conversion precedes projection. Array
publication binds every bit to this partition and rejects a missing root.
Record net-array member selections map declared cell coordinates and recursive
member offsets through `array_net_selection` before this same partitioning;
member boundaries split runs when their structural driver sites differ.

Fixed net arrays, selected ports and interfaces share canonical bits; array
publication notifies array dependencies. Keep the signal reverse index aligned
with every insertion and rebuild it after port canonicalization. Alias whole-net
views resolve selected positions lazily; retain eager first-error behavior when
endpoint validation cannot prove the complete affine range valid. True aliases
flatten MSB-to-LSB, with
ascending indexed-minus starts checked as base-width+1 before materialization.
Retain self/duplicate/net-kind/cross-scope restrictions. Hierarchical/concatenated
continuous targets use resolved sites, not function/task-output or procedural-net
write paths. A concatenated continuous target whose operands are partly alias
bits (merged port views, net-array cells) and partly ordinary nets or variables
is `AliasTarget::Mixed` (`continuous_alias_target`): the value is captured once
at the target's width, alias operands contribute through their groups' slots
and every other operand is written from its range of the value through its
lowered part (`mixed_continuous_drivers`), all in one evaluation, so one delay
covers the whole target. Other alias writers (port links, gates, pattern
leaves, clocking drives) still reject such a mix. Net-array cells named by a
concatenated continuous target count that assignment as a cell source
(`continuous_net_array_cells`).

Delayed contributions start X; genuinely driverless nets start Z. Inertial updates
own one Active event per site/array element without suspending their evaluator.
Compare pending contribution values, not resolved nets; unchanged values keep
original deadlines, changed values cancel, return to current value cancels without
replacement. Preserve full single/rise-fall/three-way delays. A one-bit target
follows the from/to table (a change to X takes the smallest delay); a wider
target takes one delay for its whole value (nonzero to zero falls, all-Z turns
off, else rises; V §6.1.3). A net delay schedules the whole resolved vector,
or each separately driven part, with the delay selected by the new least
significant bit (S2-D3); `net_delay_layout` derives the parts from every
driver site after initialization steps exist and marks driven delayed nets and
module-path destinations to start X (S2-D10, A7-D6); every other driven wire,
wand or wor group records the bit runs its sites write (`driven_runs`), which
start X until the first write of a driver of those bits (T0-D3); a constant driver's z bits are
left out (T0-D4). A net
declaration assignment's delay is that driver's delay, never a net delay (the
capture gives it only to the assignment). Selected delayed drivers and
net-array cells start X on their own bits (`initialize_delayed_lhs`). Delayed
concatenation or alias-split targets: `delayed_shadow_driver` docs (`delays.rs`);
pattern members are separate drivers. A SystemVerilog runtime-valued driver delay
(`driver_delay`, `IrInertialDelay::Runtime`) is evaluated by the driver when it
schedules; a runtime net delay registers one `SetNetDelay` updater process,
emitted before every Comb process and sensitive to its operands. Verilog-2001
rejects both (V §7.14.1). Every min:typ:max expression, folded
or lowered, selects through `min_typ_max_operand`.
Module paths lower after the net groups and their structural driver
sites exist (`collection/module_paths.rs`): one `IrModulePathSet` per
instance, terminals resolved to storage-bit ranges, delays folded through
`path_delay_ticks` (negative is zero) and expanded to twelve transitions,
one hidden `ModulePathStamp` SensLoop process on the sources. A destination
must be a whole net group driven only inside the instance subtree (Net-member
slots of collapsed inout groups are storage, not drivers); IEEE 1364-2001
also allows one driver site. Variable destinations fail with their location. A condition is lowered once per declaration in the
instance scope (`IrModulePathSet::conditions`); edges (of the first input of a list, A8-D10) map to `IrPathEdge`;
paths with exactly an `ifnone` path's terminals share a group, an
unconditional duplicate of an `ifnone` path and all but the last duplicate
`ifnone` are dropped (A8-D3; `dropped_path_pairs`, which get no VPI path
object, A19-D9). `PATHPULSE$` limits (first input and output
terminal, else module-wide; error below reject lowers reject; ticks through
`path_limit_ticks`) attach per declaration, and pulse-style declarations set
per-bit destination flags, first declaration of each kind winning.
`CodegenOptions::path_pulse` (the driver's `--pulse-*`/`--show-cancelled`)
becomes `IrModel::path_pulse`. Timing checks lower after the module paths
(`collection/timing_checks.rs`): one `IrTimingCheckSet` per instance,
terminals through the module-path terminal resolver, roles per Tables
31-1..31-12 (`$removal` by Table 31-4 in both editions, A9-D2), the derived
`$period`/`$width` data event, limits through `timing_limit_ticks` (module
unit, min:typ:max, negative is zero), conditions lowered once per set and
flagged nondeterministic for a top-level `==`/`!=`, duplicates dropped with a
warning (A9-D6), and one hidden `TimingCheckStep` SensLoop process per
design on the hidden doorbell variable (`IrModel::timing_doorbell`); the
runtime toggles notifiers itself. `$setuphold`/`$recrem` lower to two rows
(before/after the reference, with the timestamp and timecheck conditions as
`condition2`); with `IrTimingCheckOptions::negative` the instance's limits
are settled (negative sum to 0, sum 0 or 1 dropped), the delays solved per
terminal and edge class (`solve_signal_delays`, ADV-010 A10-D3/D5), delayed
signals lowered as `IrTimingLine`s into explicit nets (a structural driver
slot) or hidden variables, and every non-skew row moved onto the delayed
terminals. Invalid checks fail with their location whatever the options;
`CodegenOptions::timing_checks` (`--no-timing-checks`, `--no-notifiers`,
`--no-timing-check-messages`, `--neg-timing-checks`) then omits the sets,
the toggles or the reports, or enables negative limits; with checks off an
instance keeps only its explicit delayed signals as copies. Both
collections record, per declaration, the model rows it became
(`sdf_path_rows`, `sdf_check_rows`, `sdf_delayed_checks`); `sdf_targets`
runs the same metadata lowering and builds the SDF annotation catalog from
them (`collection/sdf_targets.rs`, `sim::sdf::SdfTargets`, including each
net's load ports for NETDELAY). The side tables never reach the IR.
`collection/sdf_annotations.rs` reads every `$sdf_annotate` call (constant
arguments only) and `--sdf` file before net groups are built: annotated
gates get writable delays (`IrInertialDelay::Annotated`), annotated
combined checks get runtime pair tables, interconnect loads get an
interconnect path set on their port net, and after the timing checks are
lowered the valued ops become `IrSdfAnnotation`s applied by
`IrStmt::SdfAnnotate` or, for `--sdf` and calls that lead an initial
procedure (A12-D1), at startup. Log files are returned in
`GeneratedModel::sdf_logs`. A design without SDF use is byte-identical.
Specify-block specparams are collected with the instance's
parameters. A design without specify blocks costs one emptiness test.
Force overlays visible storage while ordinary writes/driver slots remain live;
release retains variable value or recomputes current net resolution. A release
names its variables and arrays (`released_targets`); after all lowering
`collect_redrives` gives the synthetic continuous drivers (assignments, port
links) of those one `IrRedrive` row each: a copied source, a constant (of
the variable, or of a constant bit range of it or of one array element:
`constant_driver`), a copy of the driver's statements, or its committed value when it is delayed
(CS-D5; the runtime's record knows the bits a selected driver drives). The
runtime repeats the rows of a released variable inside the release (SV
10.6.2, CS-D3); nothing waits on them. In a model a VPI application can
reach, every continuously driven variable gets the rows that are data only,
and a run-once driver that is not a packed constant its statements (it has
no process to wake, `IrRedrive::run_once`); its expression drivers are woken instead (CS-D4) through process rows the
emitter derives from the final processes (`IrProcess::redrive_targets` is
the one definition of what a driver assigns), so no pass carries them and
such a model holds no statements for a release it may never see. Re-force replaces a matching entry per
bit. Keep typed constant-selected/concat targets; constant indexed, member and
element selects of nets become fixed parts (`normalize_force_lhs`). An element
of a static variable array (`ArrayElem`), a member of a packed-image element
(`PackedSelect` over it) and a cell of a record leaf (`PackedSelect` over a
leaf `Stream`) are located by the emitter when the statement executes, an
invalid index giving a NULL part (`validate_force_lhs`). Reject unsupported
variable selects, automatic/local captures, whole arrays, members of native
record elements and string/handle/event or whole net-array targets with
located errors.
Procedural `assign`/`deassign`: rejected by design (`statements/drivers.rs`
docs).
No subroutine/captured RHS admission without an owned activation environment.
