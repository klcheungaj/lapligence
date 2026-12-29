# Emission: model lifecycle, sharing and memory

## Model lifecycle and checks

Initialization frames allow legal zero-time declaration calls, not timing-bearing
functions. Tear down runtime queues and VPI observers before model storage.
`llg_model_start`/advance/close preserve suspended state; advance returns status 2
without cleaning up that live context. Reject double start, allow repeated
start/close, and preserve `LLG_MODEL_NO_MAIN` for host-controlled entry. The process-global runtime
supports one model, not concurrent/thread-safe instances. Keep selected value ABI
4 (legacy) / 5 (compact) and cache markers aligned; reject stale generated C.
Frame estimates use the selected descriptor: LP64 `sv4_t` is 32 / 24 bytes and
`llg_vpi_arg_t` retains conservative bounds of 64 / 56 bytes (actual 56 / 48).
Emit descriptor and complete-frame size guards
on 64-bit hosts, each distinct `_Static_assert` once per model (bodies that
share a frame type share its guard). Shared root-frame guards include the added record pointer and
its alignment; the callee arena-selection estimate excludes that root-only field. Emit `LLG_MODEL_PROCESS_ABI 3`, pass
only immutable descriptors to spawn/fork sites, and initialize through
`llg_rt_init_with_args_and_precision`; coroutine stack sizing is not model data.
Default and teardown calls for plain static storage use one file-scope pointer
table and loop per value representation, flushed at the storage section's
original position. Nets are declared zeroed (`static llg_net_t g_net_0, ...;`)
and described by data: interned per-net shapes (`llg_net_shapes[]`: width,
sign, resolution, fill, delays, driver count, interned strength, segment and
driven-run tables) and one `llg_net_storage[] = { net, shape }` row per net.
Each start runs one `llg_net_layout` loop that configures every net from its
shape and takes its contribution cells, driver pointers, index nodes, overlap
scratch, path-bit and segment records from the front of exact-size pools
(`llg_net_cell_pool`, `llg_net_driver_pool`, ...) in net order, so the driver
pointers address cells as before. Optional strength views stay per net
(`g_net_<k>.strength = &...;`, NULL unless a `%v` reads the net) and
`IrDisplayArg::Strength` formats with `LLG_FMT_STRENGTH`. Net defaults, driver
reset/destruction, index reset, driven-run starts and alias-list cleanup are
fixed-size loops over `llg_net_storage`, independent of net count, driver
count, width and resolution kind; only mutable index state needs resetting. The
silent member slots of bit-level groups come from an `llg_net_silent` table
after the layout loop (none in a model without them), so shape rows stay
unchanged. One-run views start first from
their `llg_net_views` rows (`llg_net_views_start`, after the nets start); the
other scalar aliases then copy all visible owners before binding; the
published net-array cells are one zero-initialized `llg_array_nets`
descriptor array with one `llg_array_net_cells` row per cell (its storage,
its run of `llg_array_net_parts`, width and sign), and one loop fills, copies
and binds them in array/element order. Array initialization refreshes only
its contiguous slice of that array. Runtime queues and VPI must close before these
loops destroy values and clear alias lists; repeated start/close rebuilds them.
Runs of consecutive constant startup calls (spawns, finals,
waveform registrations) use argument tables and loops in their original order;
registrations still fail startup. A combinational member
(`ExecutionModel::combinational`, `CombinationalOrder::evaluation`) is
rendered as a plain function in place of its process
(`owned::model::member_function`, `llg_comb_fn_t`): a description block (its
dependency list, the packed signals it stores through `llg_comb_store`, by
output index, a run of consecutive cells as one entry, and its
temporaries), then one evaluation. Runs of contributions to driver slots
loop over a row table, as in a process (`owned/net_batches.rs`). Its body shares like
a condition evaluator (`sharing.rs`, the instance record through `context`).
The member table `llg_comb_members` (rows in spawn order, then any member not
spawned; function, context, label, rank) follows every body;
`llg_comb_register` precedes the spawns, and each run of member spawns becomes
one `llg_comb_start(first, count)` at its position (T0-D2). With groups
(`execution::MemberFusion`, T1-D17) the table `llg_comb_groups` (each
absorbed member's row, then its root's) follows the member table and
`llg_comb_fuse` follows `llg_comb_register`; a root's evaluation is its fused
body while `llg_comb_fused` is set, else its own. A fused body may store into
several targets (sibling roots, T1-D19): the root's outputs are the stores it
renders, and its description is filled in after its body. With the VPI
catalog a release marks a member through its `LLG_REDRIVE_MEMBER` row. A
clock domain member (`ExecutionModel::domains`) joins its domain at its one
event control with `llg_domain_join_edge`, `llg_domain_join_any` or
`llg_domain_join_any_events` (`owned/event_waits.rs`) and ends each turn with
`LLG_CO_SUSPEND_AT` of that control's resume point instead of looping back to
it (`owned/model.rs`, the statement counters in front of the control repeated
there). A member whose idle turns may be skipped (`ClockDomains::skip_reads`)
names its read set before the join with `llg_domain_skip_reads`, each
storage rendered as a wait dependency (`Frame::dependency`; one that does not
render leaves the call out and the member running every turn). The call runs
once, so it stands at the end of the body, reached by a jump before the join
that it jumps back from (`Frame::domain_skip_tail`): the body's code and the
order of a shared body's record operands, which follows their first
appearance (`sharing.rs`), stay as without the option. `llg_model_start`
reserves room for every read set (`llg_domain_skip_reserve`, the counts of
`ClockDomains`). So only
members' bodies differ, and instance sharing never merges a
member's body with another process's. Generated identifiers are standard C (never
`$`, checked by the all-fixture lint).

The VPI catalog (`model/vpi.rs`) emits its object rows and expression/
statement rows packed (`model/vpi/pack.rs`, `llg_vpi_packed_t`): one string
pool, varint streams, a symbol table holding the C constants the streams
name and a reference table of the model storage the rows point at, written
as a `char[][LLG_VPI_PACK_ROW]` blob of short string literals (each piece
stays far below MSVC's 16,380-character literal limit). The object array is
zero storage and the code tables' `nodes` is NULL; the runtime decodes the
object rows on first VPI use and the code rows on first access to them
([I/O](../../rt/io.md)). Struct initializers for these rows
were most of a large catalog model's compile time; a string literal of the
same data parses in a fraction of it. Only catalog models register the blob
(`llg_vpi_model_packed`), so models without the catalog are unchanged.
`IrModel::redrives` become the const `llg_redrives` table (one row per
released cell and driver, as flat pointer arrays plus one class per row
shape), its two scratch arrays and one plain cold
`llg_redrive_N(void* context)` function per driver whose statements a
`release` statement, or for a run-once driver of a catalog model any
release, repeats (`owned/model/redrive.rs`), registered by
`llg_redrives_register`; a model without rows emits none of them. The
functions go through sharing with the condition evaluators, so the
instances of a module share one body and each row passes its instance
record. A catalog model adds process rows: `redrive_driver_targets` reads
what each final evaluate-then-wait driver assigns before rendering releases
the bodies, and `redrive_process_rows` names the root descriptor and
instance record the runtime finds the process by (`process_identity`, also
used for UDP puts), so a release through VPI wakes it and no code is
generated for it.
Type, dynamic, UDP and call-site tables stay C initializers (small, or read
at start-up).

`names.rs` owns source-name escapes (encoding: `ident` docs). Lowering retains raw source components separately from
display paths: never pass encoded components through `ident` again. Keep the
source diagnostic labels, VPI and waveform metadata, design/export
file names and foreign DPI C symbols independent of internal symbol spelling.
After frame sharing and all derived symbols are emitted, cap complete internal
identifiers at `MAX_C_IDENTIFIER_LEN` (32) through a sorted per-model registry.
Sort only the identifiers needing replacement; use hash sets for occupied-name
lookup and borrow substitutions rather than allocating per occurrence.
A replacement keeps its namespace, as many leading original-name characters
as fit, a `_h` plus base-36 registry index and any `_frame_t`/`_desc`
suffix. Leading stems retain hierarchy context without decoding source escapes;
the index makes stems with the same leading characters distinct. Reserve all
occupied identifiers, previously assigned replacements, explicit foreign DPI
names and identifiers from the embedded runtime headers, including header names
absent from the model. Runtime API/macro names and foreign DPI names are exempt
from the internal bound. The existing emitted-C identifier rewrite passes
skip literals/comments/numeric suffixes; this does not admit opaque IR fragments.
`GeneratedModel::sources()` includes `model.c` (for a large model, `model.h`
and the units cut from the text, `units.rs`) and `model.symbols.tsv`. The map
contains every renamed symbol as `short<TAB>original<NEWLINE>`, sorted by short
name, with no header; it is empty when no renames occur. The CLI writes it for
normal builds and `--gen-only` exports. Pass both files as builder extras: CMake
compiles only `.c` files and the current extra-file set owns stale-output cleanup.
Regeneration replaces the map, including with an empty map; a source set omitting
it removes the old sidecar. Keep separate-process determinism tests on both files.
Coroutine descriptor
labels and loop budgets use source process/function labels; branch descriptors use
the source owner plus `.fork`, never the helper C symbol. A shared root class's
one descriptor has a NULL name: the runtime then names the running process in
HDL backtraces, and the spawn table supplies each instance's label. IR functions without source
provenance use an unnamed-function diagnostic label.

Maintain exact scope/reference checks, array-index disposal, inert invalid handles
and source-size preflight regressions. Preserve these distinct validation layers:
Rust structure checks, real IR-to-C emitter execution, public HDL CLI runs and
handwritten C components. Hand-authored output-shape probes do not execute this
emitter. Use [ownership validation](../../../../tests/readme.md#dynamic-ownership-validation)
and its generated-C sanitizer configuration; do not infer feature acceptance from
component tests.

Frame-name fallback to model storage: `owned/storage_names.rs` module docs. Do
not add per-access scans of model signals, functions or objects: rendering must
stay linear in instances.

## Instance body sharing

`model/sharing.rs` groups compiler-owned emitted bodies by source location,
coroutine/ordinary ABI, exact canonical frame layout and typed operand shapes,
then requires exact equality after normalization. Unrepresented
references remain in the key. Widths, resume numbers, array extents and ordinary
parameter payloads remain structural; ULL payloads and selected wait-dependency
`.lsb` values of generate-instance bodies and port links (`IrProcess::port_link`,
whose selections are the instance's connection) may become record fields, and
in generate-instance bodies so may the constant bounds of `sv4_part_select` and
`sv4_part_select_to` (a genvar-dependent part-select actual folded per
iteration), the same bound in the select's native form (`LLG_NV_PART`,
`LLG_NV_SLICE_A`, `LLG_NV_SLICE_B`) and the low bit of a plain net group's
store (`llg_net_store_bits`, `llg_net_store_bits_v`, `llg_net_store_in`,
`llg_net_store_in_v`), as `int64_t` operands,
and so may a decimal cell subscript of a model array operand (`array[3]`) or
the cell argument of `llg_fixed_array_cell(&array, 3)` (an iteration's own
cells, in its wait dependencies and outputs), as `size_t` operands. Operands of one
kind whose values are equal in every member of a class read one record field:
a payload a body spells more than once (a literal in both renderings of a
narrow tree, a select bound in a test and in the value) costs each instance
one field. Module
path sets, sequential UDP state records and static nonblocking shadows
(`llg_nba_shadow_t`, one per shadowed variable and a table per array whose
cells keep shadows, `storage.rs`) are pointer operands, so path-stamp processes, UDP gates and clocked procedures of one
definition share a body. A body belongs to a
generate iteration when its label or diagnostic name spells an indexed scope
(`tb.g[3].always`: labels keep the written name, only C identifiers encode
it); the same test applies to coroutine processes, functions and branches and
to plain functions. Path and timing condition evaluators come from specify
blocks, which are never in a generate scope, so their payloads stay
structural; they share a body with the instance record passed as the set's
condition context. Net driver slots (`.drivers[slot]`, the slot argument of
`llg_net_write*`, `llg_nba_net_*` and `llg_inertial_*net`) and an SDF-annotated
gate's `llg_sdf_gate_delays` index are identity operands of every body.
So is the site argument of a randomize feed call (`RAND_FEED_SITE_ARGUMENT`,
one position earlier for an inline-constraint feed, which takes no
receiver), and a feed's temporary count (`<feed>_temps`) is a `size_t`
operand: the feeds of an inline-constraint call site in each instance copy
of a body, whose origin names no instance, share one body, and so do the
bodies that call them.
Statement coverage counters are elements of one model array
(`llg_scov[entity]`): a body's accesses become `llg_scov[base + offset]`
with its lowest entity as one `uint32_t` record field, so instances whose
bodies count the same statements at the same relative entities share the
body (the offsets are part of its normalized source).
A coroutine process's per-site mutable state (inertial handles, sparse-array
handle keys, delayed batch handles) is a file-scope object named after the
process (`Frame::site_static`), registered as a pointer operand, so instances
keep distinct state while sharing the body; other bodies keep function-local
statics. Event-expression evaluators (`IrPreFn::MonEval`/`RealEval`) stay one
per process: their `eval_context` is an owned frame reference, so a process
whose wait names one keeps its own body.
Only known activation/net-contribution identities become scalar operands.
Bodies with local static storage stay separate. The action processes of
registered concurrent assertions (`IrModel::evaluated_assertions`) share like
startup roots, but their class key also holds their resume-site rows and host
flags, so every action class has one descriptor. Its
`llg_assertion_action_class_t` (`llg_action_class_<class>`: descriptor,
record array, stride, count) is the one reference the registration rows of
its members name, each with its member record (`pass_member`, `fail_member`,
`LLG_ASSERTION_ROW_PASS_SHARED`/`_FAIL_SHARED`); the runtime spawns the
action with that record (`llg_instance_root_t`). Other roots spawned outside
the startup tables (callback hosts) stay separate: nothing would pass them a
record.

Only a body that as many others as a group needs agree with in source location
and number of lines is normalized; a design without repeated bodies pays for the
comparison of these two.
Candidates enter exact sharing groups as they are rendered; each group retains
one normalized source and key. Every member retains its typed operands, including
each generated constant occurrence and its width/sign, even after its duplicate
normalized source is released. An operand is a shared kind (declaration, shape,
access) plus a value; registry entries and scalar literals are interned per pass,
never copied per occurrence. A member whose body the shared entry replaces drops
its rendered source.

## Generation memory

Rendering must not accumulate on top of the execution IR. Retained rendered
bodies are shrunk to their length; a finished `FrameLayout` drops its name and
access indexes (`release_emission_state`), keeping only the block tree, fields
and call slots that frame grouping, sharing and metadata read. The production
path (`render_with_value_config`) owns the `ExecutionModel`: it releases each
process's operations after that coroutine body is rendered, so a fact needed
later must be recorded on the artifact, and a changed
arena-callee set is reanalyzed in place. The borrowed test API keeps the model
intact and clones only for reanalysis. Assembly moves bodies into the model text
and drops artifacts before the identifier pass, which bounds identifiers in the
text's own buffer. Any change must keep `model.c` and `model.symbols.tsv`
byte-identical between the owned and borrowed paths.

`LLG_SHARE_MIN_INSTANCES` is a positive integer (default 4); `unlimited` disables
sharing. The default leaves pairs and triples independent, reserving record and
hidden-call overhead for classes with a larger reduction in repeated code. Each qualifying class emits one body and one static const record array
(`llg_body_instances_<k>[member]`). When every member's site table is equal a
root class also gets one descriptor and site table; its members are spawned by
`llg_model_spawn_class(class, first, count)` over `llg_model_body_classes[]`
(descriptor, records, stride, record and name offsets, an optional label table,
region), in their original spawn order.
Operands equal across all members stay direct constants/references. Shared root
frames add `_llg_instance` immediately after the header; spawn tables supply its
`offsetof` and initialize it before execution, including Reactive program roots.
Runtime labels and all model storage remain distinct; descriptors and site tables
remain distinct unless the class descriptor above replaces them.
Metadata offsets use the resulting frame type. Shared callees/fork entries keep
small ABI-preserving thunks forwarding a hidden record argument; their frame
layout and arena/poll analysis therefore do not change. Shared bodies resist
compiler inlining/cloning to avoid recreating the duplicated code.

The immutable record pointer is reconstructed at every entry, before dispatch;
it is not a C9 local whose initial assignment can be skipped on resume. Records
hold model-lifetime storage/descriptor addresses, never activation locals. The
frame lint must recognize shared-body signatures and narrowly permit addresses of
record-referenced model storage while retaining its cached-field and overlay checks.
