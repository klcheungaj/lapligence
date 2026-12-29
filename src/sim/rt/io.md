# Runtime: I/O, VPI and waveform

Keep hosted C descriptor namespaces separate: FD bit 31 with preopened standard
streams, MCD bit 0 stdout and bits 1..30 channels. Fan-out applies only to MCDs.
Typed scanners validate
suppressed assignments and leave unmatched delimiters unread; targets are borrowed
for calls. `$system` requires explicit `LLG_ALLOW_SYSTEM`; retain host C status and
distinguish omitted system(NULL) from an empty command.

`scheduler/output_files.c` reads run-time output settings at every init:
`LLG_SIM_OUT_DIR` (created if missing) prefixes relative write paths only —
waveform, `$fopen` w/a modes, `$writemem*`, the log — never reads;
`LLG_SIM_WAVE_FILE` replaces `$dumpfile`/`dump.vcd`; `LLG_SIM_LOG_FILE` starts a
once-per-process forked tee (POSIX only; Windows reports an error; the platform
layer returns the reason and `output_files.c` reports it as a SIM-010 error that stops the run) that survives
simulator crashes, shares one pipe when stdout/stderr reach the same file, and is
joined at exit. `llg_wave.c` reads `LLG_SIM_OUT_DIR`/`LLG_SIM_WAVE_FILE` itself in
`llg_wave_model_init`, keeping the waveform unit scheduler-independent.
`llg_wave_start` (generated for `llg --wave`) records its file as the override
unless `LLG_SIM_WAVE_FILE` set one, opens it and selects at time zero after all
registrations; afterwards `$dumpfile`/`$dumpvars` are ignored while the other
dump controls still apply.

Memory images preserve X/Z, comments, addresses, views and loaded prefixes on
failure. Keep edition-specific default address order, explicit direction, short-word
padding, truncation/original-width enum validation and sparse-file diagnostics.
For the admitted signed `@` extension, check hexadecimal magnitude against the
signed index range before applying the sign; leading zeroes cannot affect the
index, and selected-view bounds must be checked before writes.
`memory_io.c` reaches fixed arrays, packed images (`llg_image_memory_*_view`
on an `llg_memory_image_t`, cell 0 in the most significant bits; a published
image is a variable's own storage, loaded in place under the `llg_ba` force
and region rules and published once like `sig_write_ranges`) and dynamic arrays or queues
(`llg_dyn_memory_*`/`llg_queue_memory_*`, current size, never resized; a
`total` 0 slice must lie within that size, and reversed bounds select no
element; one contents notification after a load), and dynamic arrays or
queues of fixed arrays (`llg_*_rows_memory_*`: one `llg_value_t` element;
cell `i` is item `i` of that row) through one storage abstraction, so parsing, addressing and range checks
stay shared. Integral-index associative arrays (`llg_assoc_memory_*`) share
the tokenizer and word conversion but address by key: start, finish and wide
`@` addresses are cast to the index type, each word is an
`llg_assoc_set_integral`, and a dump writes `@key` before every entry in index
order (S27-D15..D17). Associative arrays of fixed arrays
(`llg_assoc_rows_memory_*`, an `llg_assoc_value_t`) take one element (`row`
is the key; a load creates a missing element after the file and range are
validated through `llg_memory_storage_resolve`, a dump of a missing or
unknown key writes the default value, S27-D23..D25); the whole container is
not a memory (S27-D22). Report through
`llg_memory_warning` (missing file, word-count mismatch, X/Z conversion, empty
resizable array) or `llg_memory_error` (malformed token, address outside the
task range or memory, enum value, invalid range, a generated `origin` of
`UINT64_MAX` marking a runtime index or slice position outside the memory,
I/O failure); their effect and the `$writemem*` range check are in `memory_io.c` comments
(decisions S27-D5..D9 in `docs/lrm_decisions.md`).
`$sreadmemb/$sreadmemh` (ADV-026) call the same read entry points inside a
`llg_memory_text_begin(data, length)` / `llg_memory_text_end()` pair the
emitter generates: `llg_memory_open_read` then serves the text instead of
opening the file `path` names (which only labels the diagnostics, printed as
`memory string`), through the `llg_memory_stream_t` that every parser function
reads, so file and text loads share one tokenizer, address and range rules
(S26-D16..D20). The text is not copied and not NUL-terminated; the stream stops
at `length`. A file is read in blocks of `LLG_MEMORY_READ_BLOCK` bytes, and the
digits of a word are collected before its value is built once at its width. One slot suffices because a load never suspends. Do not add a file
read path that bypasses `llg_memory_open_read`.
Binary rank-one `$fread` advances low-to-high HDL addresses independently of physical
declaration order, clamps count at the high bound, and consumes/writes nothing for
invalid/unknown bounds or negative count. Keep element owners across callbacks;
this does not qualify multidimensional binary reads.
Scans (`scanning.c`) assign a destination only after its conversion
succeeds. `%u`/`%z` read 32-bit little-endian vecval words (aval then bval; this assumes
a little-endian host, true of every supported target),
assign nothing on short data, and `$fwrite` writes the same encoding. `%t`
scales in decimal through the `$timeformat` unit into the caller's unit.
Integral `$sscanf` sources drop leading zero bytes; NUL is white space.
Container `$fread` notifies once after the read, and a short final word fills
only its high bytes. `$ungetc` returns 0, and a successful seek clears the
slot's error and EOF state. Invalid descriptors leave destinations untouched; `$fread` then ends the run and
the other input functions return their failure code (`file_io.c`,
`lrm_decisions` S26-D*).

Monitor registration/enabling forces a postponed report; only registered signal
changes dirty later reports. `$monitor` owns one list (a new call replaces it)
governed by the `$monitoron/$monitoroff` flag, which outlives the list; any
number of `$fmonitor` lists are independent entries that `$fclose` removes with
their last channel. An invalid descriptor registers nothing. Strobes wait for
settled NBA-triggered work and print before the slot's monitors. `%t` retains caller units; design-wide timeformat
never changes scheduler time. Integer queries use quotient/remainder, halves up;
realtime is fractional. The runtime consumes integer design-precision ticks;
codegen owns scaling.

The VPI object model the runtime serves (every object type with its
properties, relations and iterations, the callback reasons it takes and the
`vpi_control` operations, and the status of each) is recorded in
[vpi_catalog.txt](vpi_catalog.txt), which `tests/runtime_vpi_catalog.rs`
keeps in step with the dispatch of `llg_vpi.c`, `llg_vpi_dynamic.c`,
`llg_vpi_runtime.c` and `llg_vpi_services.c` and the
ADV-019 catalog walk checks against a run. A dispatch case added for a
property, relation, iteration, callback reason or control operation needs
its catalog row; a query outside the catalog fails with an error (decision
A19-D26). `tests/fixtures/runtime/vpi_annex_kml.tsv`
holds the Annex K, L and M listings the headers are checked against.

VPI handle encoding and lazy catalog indexing: `llg_vpi.c` header and catalog
comments; keep model init O(1). A registration only allocates the handle slot
table (`vpi_slots_ready`); the catalog is validated and indexed (`vpi_ready`)
on the first use that can reach a design object (a call site of a registered
task compiles at start-up and is one), so an application that only registers
system tasks and functions the design never calls pays nothing per catalog
row.

Packed catalog rows (`llg_vpi_packed_t`, `llg_vpi_model_packed`): a catalog
model emits its object rows and expression/statement rows as one blob
instead of C initializers (a large catalog's initializers were most of its
C compile time), with `llg_vpi_objects` zero and the code tables' `nodes`
NULL. `vpi_ready` first decodes the object rows (`catalog_unpack`): the
string pool is copied to the heap and the rows' names point into it;
connections, dimensions, instance properties and timing are heap arrays.
The code rows are decoded and validated on the first access to them
(`code_nodes`, through `code_at`), so an application that never asks for an
expression or statement never pays for them (on `many-registers-10k` they
are 400,000 of the 460,000 rows). The heap is released by
`llg_vpi_shutdown`. Stream values are varints of the
`pack_alphabet` characters (five data bits, `0x20` while more follow; signed
values zigzag). Object stream: the totals of connections, dimension pairs,
instances, timings and declared delays, then per row: type (symbol), name,
full name, definition name, file (strings: pool offset + 1), line, width,
`is_signed | is_real << 1 | is_net << 2`, parent (row + 1), time unit,
subtype and flags (symbols), left, right, dimension count and pairs, port
index, target (row + 1), constant (string), real constant (IEEE bits),
typespec, detail (symbol), connection count and connections (kind and const
type symbols, object, offset, select width, left, right, width, signed,
code, direction symbol, value string, role symbol, edge, condition),
activation declaration and instance, timing (0, or 1 then op count with an
ops reference when nonzero, declared count and values, count, polarity and
data polarity symbols, ifnone, delay), shape, code, instance (0, or 1 then
its fields), strength (0, or 1 then two symbols), and the reference mask
(`PACK_REF_*`) whose set bits take the next `refs` entries in bit order.
Code stream, per row: type, subtype, role, qualifier and flags (symbols),
width, file, line (difference from the previous row), object, scope + 1
(difference from the previous row), first child (difference from the row
index), count, data, typespec, span. The emitter side is
`src/sim/emit_c/model/vpi/pack.rs`; any decode error (an overrun, an index
out of range, a stream not consumed exactly) fails the first use like an
invalid catalog. Slots made inside a compiletf/calltf (argument handles and
iterators, element/select arguments) are owned by that invocation and released
when it returns; the call handle itself persists per call site with its user
data (every request shares it; releasing it is a no-op, 37.2.2). sizetf runs once per registration after the first site's compiletf with no
active call. Retain error records, real catalog width 0 and simulator-owned value
buffers valid until the next query/shutdown. Puts go through `llg_ba`/`llg_ba_d`
(no delay), delayed calls (`llg_schedule_delayed_call`: delayed modes, one
carrier process per pending `vpiSchedEvent` record, written in its Active
turn, decision S42-D5) or the force table (`llg_force_value_parts`, `llg_force_real_value`, release through
`llg_release_parts_scheduled`/`llg_release_real_scheduled`, which
re-establish the continuous drivers of a variable: copies, constants (also
of parts and elements), run-once drivers and delayed drivers in place,
expression drivers by waking their process, decision CS-D4). Tear down VPI/runtime queues before
model storage.
`vpi_mcd_*` (38.24-38.29) run on the `$fopen` table through `llg_file_mcd_*`
and `llg_file_name` (`llg_rt.h`): channels opened on either side work on both,
VPI writes are flushed per call like `$fdisplay` so the two interleave in call
order, closing a channel cancels its monitors and strobes as `$fclose` does,
and each slot keeps the name it was opened with. A file descriptor (bit 31) is
refused except by `vpi_mcd_name` (A20-D1..D4).
`vpi_get_value_array`/`vpi_put_value_array` (38.16, 38.35) work on whole
unpacked array rows: the section is validated (array, element type, format,
indices, count) before any value moves, gets fill one simulator buffer
(`array_values`, overwritten by the next call) unless `vpiUserAllocFlag`
names the application's, and puts write element by element through
`llg_ba`/`llg_ba_d` like `vpi_put_value` with `vpiNoDelay`; with
`vpiPropagateOff` they store through `llg_store_unpublished`/`_d`, which skip
the publication, so no fanout is notified (A20-D5..D8).
`vpi_put_value` to a sequential UDP (38.34, A19-D74) goes through the
catalog's put record (`llg_vpi_udp_put_t`, emitted only into catalog
models): it writes the state digit, drops the instance's pending inertial
update (`llg_inertial_drop`), wakes the gate process like an input change
(`llg_rt_thread_wake`; the processes are found once, on the first put, by
root descriptor and shared-body instance record through
`llg_rt_visit_processes`) and, when that woke it, queues a zero-delay call
after it that makes the update its evaluation scheduled due now
(`llg_inertial_due_now`); a gate already due to evaluate an input change
keeps the instance delay. The gate's wait and body are those of a model
without the catalog.
`cbForce`/`cbRelease` use `llg_force_watch_hook` and `cbDisable`
`llg_disable_watch_hook` (`llg_rt.h`): the runtime calls them after a force or
release statement, or a `disable` that ended something, behind one unlikely
branch. The force hook gets the statement's parts; `llg_vpi.c` maps them back
to catalog rows through a storage-address index built on the first such
registration (net array elements through the alias that publishes them) and
reports a `SLOT_STMT` handle released before the dispatch returns. VPI's own
force/release puts do not report (A20-D9). Rows of named blocks, tasks and
functions carry their `llg_disable_target` identity
(`LLG_VPI_OBJ_ACTIVATION`) for `cbDisable` (A20-D10).
Assertion callbacks (39.4) use `llg_assertion_watch_hook`. The runtime raises
an attempt event (start, success, vacuous success, failure, disabled, killed)
with the attempt's start time only for an assertion item whose `watches`
count `vpi_register_assertion_cb` raised; every engine attempt record
carries its start time for this. Events raised inside the assertion engines
are queued and delivered when the outermost engine call returns
(`assertion_events_enter`/`leave` in `coverage/assertions.c`), so a callback
may call `vpi_control`, `vpi_put_value` or remove callbacks without seeing a
half-updated attempt list. The Observed pass that evaluates clock ticks
leaves through `assertion_events_leave_tick`, which sorts its batch by
instance group, then latest start first, then queue order (A17-D9); an
unwatched model never queues, so it never sorts. The generated model calls
`llg_vpi_procedures_started` after spawning its time-zero procedures and
before the always_comb/always_latch ones; when an application registered a
system task or a callback, it queues the Active event that runs
`cbAssertionSysInitialized` and `cbAssertionSysOn` (A17-D10); without one
the run's scheduler passes are unchanged. `vpi_control` assertion operations go through
`llg_acov_control`: concurrent assertions change their runtime record,
immediate and deferred ones the item's `control` bits, which the generated
code of a model with a VPI catalog reads per check. The item table stays
bound after the runtime cleanup so `cbEndOfSimulation` reads final counters
(A17-D1..D3). FSM handles (`SLOT_FSM`, `SLOT_FSMSTATE`) index the FSM
coverage table of `coverage/fsm.c` (A17-D13); that table's visits stay
bound after cleanup too. FSM coverage shares the value-watch rows of
`cbValueChange` (`value_watch_notify`), so a removed callback leaves the
FSM's watch in place. Statement and toggle coverage (A19-D46): a statement handle
(`SLOT_CODE`, or the object of a block or loop scope) tallies the
`coverage/code.c` entities of its code entry and every entry below it
(`llg_scov_at_code`); a net, variable or bit handle (`SLOT_OBJECT`,
`SLOT_SELECT`) reads its signal's bits through `llg_tcov_at_object`, whose
catalog row codegen links by full name. Toggle watches share the same
value-watch rows. An item's `code` names its entry in the expression object
table (models generated with `--vpi`): the entry is not a handle; its
children are the 37.46/37.51 relations (`vpiClockingEvent`,
`vpiDisableCondition`, `vpiProperty`, `vpiExpr`, `vpiStmt`, `vpiElseStmt`).
Sequence and property declarations are table roots scoped to their
instance; an instance links to its declaration through a
`LLG_VPI_CODE_LINK` entry. A record placed on an instance
(`instance_code`) watches the item whose whole property it is and maps a
vacuous success to a success (A17-D4, A17-D5).
Built-ins are never dispatched to a registration under their name: after
plugin startup, `llg_vpi_check_builtin_overrides` fails the start, naming the
call, when an application registered a built-in the model runs natively
(decision S99-D6). It returns at once without registrations; the generated
model emits the table and the call only when it calls built-ins.

VPI callbacks (SIM-043) are records owned by the registry from registration
until removal or, for time and action reasons, retirement after they run.
Fired copies (`SLOT_FIRED_CB`, S43-D4, `LLG_VPI_MAX_FIRED_CALLBACKS`): `llg_vpi.c`
comments.
Time reasons are one-shot region callbacks in their Table 4-1 PLI region
(`cbNextSimTime` through `llg_time_slot_hook` at each Pre-Active pass);
`cbReadWriteSynch` takes `LLG_REGION_PRE_NBA_PLI` and `cbNBASynch` the
following `LLG_REGION_PRE_NBA`, so work a read-write callback wakes runs
before `cbNBASynch` (S43-D1); a zero-delay `cbAfterDelay` registered after
Pre-Active goes to `LLG_REGION_INACTIVE` (S43-D2).
`cbValueChange` uses `llg_value_watch_add_at_check`: a waiter-less
subscription on the address's wait row that `sig_publish_changed`/`real_write`
already look up, counted in the row's check consumers, so a write in a process
turn or NBA batch opens a change record and the hook runs once at its check
when the value differs (T1-D11), after the other check consumers; a write
outside a turn runs it at once after every runtime consumer. Never add a
separate per-store lookup. A whole-array record holds one watch entry per element (bounded by
`LLG_VPI_MAX_ARRAY_WATCH_ELEMENTS`), so element writes stay on that path. Dispatch collects records in registration order before running any
(value changes then run newest first, S43-D6) and frees removed ones only when
the outermost dispatch ends, so callbacks may register/remove any callback.
Watches end with the runtime lifetime (`free_value_watches`), so VPI removal
after cleanup is a no-op.
A `cbValueChange` on a named event counts a watch on its event object
(`llg_event_watch_add`, `vpi_watches`): every trigger of a watched object calls
the same value-watch hook with the object as key after waking its waiters, so
the callback runs before the woken processes (A19-D8); unwatched objects pay one
predictable branch per trigger. The count belongs to the VPI layer, so
`llg_event_object_reset` keeps it.
Structure objects (ADV-019 family 2) are catalog rows without storage:
`conns` gives each its expression connections (port high connection, cont
assign lhs/rhs, primitive terminals) as compile-argument references plus
constant digits, which `conn_handle`/`read_conn` turn into the object, select,
element or a `SLOT_CONN` handle. Port bits, primitive terminals and interface
port reference objects are dynamic slots on their row (`SLOT_PORTBIT`,
`SLOT_PRIMTERM`, `SLOT_REFOBJ`). A scalar member of a chosen column record is a row with
`LLG_VPI_OBJ_FIXED_CELL`: the row names its one-cell descriptor, and decoding
materializes the cell, which never moves. An unpacked array member of a
structure kept one packed or real leaf per cell is a `vpiRegArray` row with
`LLG_VPI_OBJ_CELLS`: its storage is a table of the cells' addresses in
row-major order and its `dims` the member's ranges; a member kept in a
descriptor column uses that column. A string, handle or container member is
a dynamic row of its own (decision A19-D89). A named event array is one
`vpiNamedEventArray` row whatever its size: its `storage` is the
`llg_event_t* const[]` of its declared events or, with
`LLG_VPI_OBJ_EVENT_CELLS`, the fixed view that keeps its events on use, and
its elements are `SLOT_ELEMENT` handles made on request (by index, name or
scan); a wait, trigger or callback through one reads the element's event,
which creates a stored-on-use cell (decision A19-D69). Unnamed rows (`LLG_VPI_OBJ_UNNAMED`) are left
out of the name index; instance array elements are found by composing the
array's full name with the indices.
Net and variable connectivity (vpiDriver, vpiLoad, their local forms,
vpiPortInst, vpiPort, vpiPrimTerm, vpiContAssign, vpiPathTerm, vpiTchkTerm,
vpiResolvedNetType; decisions A19-D33 to A19-D35) is derived at runtime: the
first such query builds a link table from the rows' `conns`, port targets
and the force statements of the code tables (one link per referenced bit
span, sorted by net), so a model whose applications never ask pays nothing
and lowering emits no extra tables. Forces are matched to the live entries
of the scheduler's force table (`llg_force_entry_view`) by their target
bits. VPI models never collapse ports, so the simulated net of 23.3.3.7 is
recomputed from the net-to-net port links. Continuous assignment bits are
`SLOT_CABIT` slots on the assignment's row.
Expression and statement objects (ADV-019 families 3 and 4) live in
`llg_vpi_code_tables_t` (registered by `llg_vpi_model_code`, NULL without a
catalog): one 48-byte `llg_vpi_code_t` per expression or statement
(decoded from the packed rows on first access), its
children contiguous after it with the relation that reaches each (`role`),
plus interned texts (names, literal digits), file names and select ranges.
Process, task, function and named-block rows, connections and call-site
arguments point at their root with `code` (index + 1). Entries flagged
`LLG_VPI_CODE_ALIAS` stand for a catalog row and hand out that row's
handle; `LLG_VPI_CODE_HIDDEN` entries are implicit conversions, skipped for
handles and applied when evaluating; `LLG_VPI_CODE_OPAQUE` entries answer
type, size and line only; `LLG_VPI_CODE_TEMPORAL` entries are sequence and
property operations, with operands and no value, and `LLG_VPI_CODE_STRENGTH`
marks those that answer `vpiOpStrong`. Other entries become `SLOT_CODE`
handles on demand. `code_eval` evaluates a tree through the value facade
with the frontend's widths; `decompile` rebuilds the source spelling with
Table 11-2 precedence, and Table 16-3 precedence for sequences and
properties, into one buffer that each `vpiDecompile` overwrites.
Dynamic objects (VPI-O4, `llg_vpi_dynamic.c`) are catalog rows flagged
`LLG_VPI_OBJ_DYNAMIC` whose `storage` is the string, handle or container
global and whose `shape` indexes `llg_vpi_dynamic_tables`. Class objects,
properties and elements are dynamic slots (`SLOT_CLASSOBJ`, `SLOT_PROPERTY`,
`SLOT_DYNELEM`) that keep the object's address, never a reference the
collector sees; an element keeps (row or property, index or key) and
re-resolves at each access. An element below the first level (a leaf of a
nested container, a cell of a multidimensional fixed array, a member of a
structure element, shape `LLG_VPI_SHAPE_RECORD` with its
`llg_vpi_member_t` rows) keeps its further steps in a path the slot owns
(`use`, `span`), resolved level by level from the top container; a write
publishes through the top container (decision A19-D87). An array member of
a structure value is a container shape with `inline_value` (one
`LLG_VALUE_FIXED_ARRAY` item of the record) and `dims`, the ranges a
fixed-size class instance property also carries; a step path ending at
such a member is the array var, one going past it an element, and a
structure property kept as a record value is the top of its members'
paths (decision A19-D89). The path, name
and static-property helpers are `LLG_OUTLYING` (with `dyn_element_by_index`
and `rts_auto_iterate`), so their code sits behind `.text` and adds no
`.cold` part in front of it: the model and the scheduler keep their
addresses in `--vpi` models. A static class
property is an ordinary catalog row (with the rows of its members and
elements) named `scope.Class::name` and flagged
`LLG_VPI_OBJ_CLASS_STATIC`, which keeps it off its scope's lists; the
`llg_vpi_class_static_t` table names the rows a class declares, which
are listed after the instance fields of objects and definitions, and a
name through a class variable (`tb.p.s.a`) is looked up below the row.
Class definitions, typespecs and extends
objects are static slots after the catalog rows, followed by one
`SLOT_CLASSITEM` slot per `llg_vpi_class_item_t` (methods, their io
declarations, parameters); a class's items are contiguous, a method's io
declarations follow it and name it through `owner`. Field records carry the
rand qualifier, visibility, const flag and the index of the hidden
`rand_mode` off bit that `vpiIsRandomized` reads. An `event` property has
shape `LLG_VPI_SHAPE_EVENT`: its storage is the handle slot naming the
synchronization object, it is listed by `vpiNamedEvent` and not by
`vpiVariables`, and a put triggers it (decision A19-D45). An `event` array
property is a fixed-size container shape of type `vpiNamedEventArray` whose
`left`/`right` hold its declared range: it is listed by
`vpiNamedEventArray`, its elements are `SLOT_DYNELEM` slots whose event is
the element's `LLG_VALUE_EVENT` handle, and a put to one triggers it
(decision A19-D80). A scope's `vpiImport` items are the
`scope_imports` pairs of the type tables, catalog rows or class layouts
(`LLG_VPI_IMPORT_CLASS`), found by binary search (decision A19-D79). A constraint item names
the hidden root code entry of its constraint items (37.30, 37.34) and its
`constraint_mode` off bit (an object field, or the static signal of a
static constraint); a constraint obtained from an object is a dynamic
`SLOT_CLASSITEM` slot that tracks the object like a property handle. A live table assigns `vpiObjId`s and marks
objects some handle names. The collector's reclaim hook marks the dying
objects, runs `cbReclaimObj`/`cbEndOfObject` (navigation and puts refused),
releases every slot and iterator into them and forgets their ids; with no
named object and no object callback it returns at once. A class variable's
`cbValueChange` watches the variable's `_llg_dep` change marker
(`LLG_VPI_WATCH_OPAQUE`, NULL value).
Runtime structures (`llg_vpi_runtime.c`, after `llg_vpi_dynamic.c` in the
same translation unit) answer before the shared dispatch: user systf and
callback lists from NULL, the time queue (`SLOT_TIMEQ`, one per distinct
future time from `llg_rt_pending_times`, which reads the scheduler queues
only when asked), UDP definitions from the code tables' `llg_vpi_udps`
(`SLOT_UDPDEFN`, `SLOT_UDPIO`, `SLOT_TABLEENTRY`), `vpiUse` from the
connectivity links and the code rows flagged as aliases, mapped to their
enclosing statement (A19-D43), and an iterator's `vpiUse` (its reference
object, recorded at `vpi_iterate`).
Threads and frames (A19-D44) are named, never pinned: a `SLOT_THREAD`
handle holds a process's registry slot and per-run identity, checked
against the scheduler at each use (`llg_rt_thread_live`); a `SLOT_FRAME`
handle adds the serial of one activation on the frame stack the bridge
keeps per process. A catalog model brackets each task and function body
with `llg_vpi_frame_enter`/`llg_vpi_frame_exit`, which run only while
`llg_vpi_frames_on` is set (an application's startup routines ran); a
model without an application pays one load and branch per call, measured
within noise on a call-heavy design, and tracking costs about 5% there.
The scheduler reports thread creation (roots with `LLG_DESC_PROCEDURAL`),
ends and watched turns through `llg_rt_set_thread_hook`, which the bridge
installs with frame tracking and removes at shutdown.
A frame's `vpiOrigin` is the code row of the call that activated it: the
caller stores `llg_vpi_next_origin` (row + 1) just before a call it makes to
a framed subprogram, and frame entry takes and clears it, so an entry no
source call made (a continuous assignment, a DPI export) has none
(A19-D75). `vpiAutomatics` (A19-D76) reads a static `llg_vpi_auto_t`
descriptor table per subprogram (name, type, line, dynamic-layer shape and
typespec, flags) and an activation's `void*` address array, filled as
formals bind and body declarations run (`llg_vpi_frame_enter_autos`, which
stores the table in the array's entry 0, so the per-call frame record stays
32 bytes and cache-line aligned: a 48-byte record slowed deep recursion by
about 4%); a
`SLOT_AUTO` handle names one entry of one frame serial and reads, writes
(`vpiNoDelay` only, 37.39 detail 3) and types it through the dynamic
layer, failing once that frame has ended (A19-D77). The elements of a dynamic, queue or
associative array automatic are dynamic-layer elements whose container row is
`DYN_AUTO_ROW` with the frame serial in `right`, resolved through the frame
stacks at each query (A19-D82). The elements of a fixed-size array automatic
and the members of an unpacked structure automatic are parts of its `SLOT_AUTO`
handle (`count` = element offset + 1, `lsb` = member node + 1): a packed image
(`LLG_VPI_AUTO_IMAGE`, the leftmost element in the most significant bits, also
behind a `ref` descriptor) or a `double` array (`LLG_VPI_AUTO_REALS`) is read
and written in place, with the same ended-frame error (A19-D83, A19-D84).
`vpi_handle_by_name` finds an automatic, element or member of the innermost
live activation of the named subprogram once the static lookup fails (A19-D84).
A fixed-size array automatic kept in a keyed container is read cell by cell
through its `llg_fixed_array_t` (`LLG_VPI_AUTO_FIXED`); an unpacked
structure automatic kept as a record value is a dynamic-layer record whose
members are dynamic elements; an element of an unpacked array member of a
structure kept as a packed image is a part whose `span` is its element
offset + 1. A block's locals are table entries flagged
`LLG_VPI_AUTO_BLOCK`, named by their block path (`blk.x`): the declaration
stores the address and the block's end (and every jump out of it) clears
it, so `vpi_handle_by_name` and `vpiVariables` of the block find them only
while the block runs, and `vpiAutomatics` skips them (A19-D88). A sparse
module array (`LLG_VPI_OBJ_SPARSE`, its storage the `llg_fixed_array_t`)
reads cells without allocating and writes through `llg_ba`, so waiters and
callbacks see the change (A19-D88).
A model ends a frame
before releasing the value scopes that hold its body locals, so
cbEndOfFrame still reads them (A19-D78).
Module paths (a row per input and output pair) and timing checks (VPI-T1) are
unnamed `vpiModPath`/`vpiTchk` rows whose conns carry a role (`LLG_VPI_ROLE_*`: path input, output, data,
condition, check reference/data term, argument, notifier, term condition),
an edge and a condition index; terms are `SLOT_TERM` handles on the conn.
Their `llg_vpi_timing_t` holds the declared delays or limits in ticks and
the `llg_sdf_op_t` list that addresses the runtime tables; primitives and
continuous assignments carry one too. `vpi_get_delays` reads the live
tables (path delays and `llg_module_path_pulse_limits`, gate triples, check
limits); `vpi_put_delays` builds an annotation from the row's ops and runs
it through `llg_sdf_apply`, so a write behaves as SDF annotation does. Writes
need the tables codegen reserves for a `--vpi`/`--dpi-lib` model
(`llg_vpi_model_delays`, which also passes the min:typ:max selection).
`cbTchkViolation` installs the timing-check violation hook on its first
registration and maps the check back to its row through an index built on
the first violation; the hook is removed at shutdown.
`vpi_put_value` fails in read-only regions without touching the runtime's
fatal region check; zero-delay time callbacks are refused there before
scheduling. `vpi_control` stop/finish use `llg_rt_control_stop/finish`
(levels outside 0-2 report as 1, S43-D8); a stop from the start callbacks uses
`llg_rt_control_stop_before_run`, which under the EXIT policy suspends before
the first `llg_rt_run` (the generated `main` then skips the advance, S43-D10);
`cbEndOfSimulation` runs once, from advance or close.
The action callbacks live in `llg_vpi_services.c` (after `llg_vpi_runtime.c`
in the same translation unit, decision A20-D20). `cbError` installs the
runtime error hook (`llg_rt_error_hook`; the severity reports, default
assertion failures and the runtime's own error reports call
`llg_rt_note_error`) while a record exists and runs its records inside the
report. `cbPLIError` queues each error status `vpi_set_error` records (at
most `LLG_VPI_MAX_PLI_ERRORS` between two safe points) and `cbSignal`
installs a C `signal` handler that only sets a flag; both run their records
at a safe point: the next `vpi_enter`, the return of a callback or calltf, a
time slot (they install the time-slot hook) or the end of simulation.
`vpiStrengthVal` of a resolved net (a catalog row whose `packed` is its
`llg_net_t`'s `resolved`) reads the net's strength view
(`llg_net_strength_snapshot`: the published view, or one computed from the
drivers); a `cbValueChange` record with that format also watches the view,
attaching a VPI-owned one (`llg_net_strength_attach`) to a net without a
`%v` consumer, and fires when the codes of its bits change (A20-D21).

End-of-step recording, the pending dump and the producer-side dump state
(SIM-047, S47-D1..D8), the writer's comparison with the last record and its
registration order (S47-D14) and the per-delta build (`LLG_WAVE_DELTAS`,
S47-D15, a separate runtime archive): `llg_wave.h` and `llg_wave.c` comments. Registrations name
static model storage only (signals, record members, fixed arrays, static block
and subroutine variables, the object declared with an event); nothing
collectable is registered, so no handle outlives its storage. A scoped
registration carries one letter per scope for its `$scope` type; an event has
no value, so a trigger only marks it and the writer emits the marker.
The producer/writer threading and fence rules are in the `llg_wave.c` comments.
A second producer needs a separate ring or changed concurrency design.
Only the simulation thread prints waveform reports, each in one stdio call: the
writer stores its single error report and `llg_wave_slot_end`/close print it
(S47-D11). The exception is libfst, which prints a failed `fstWriterCreate` step
with its path and OS error from the writer thread, before the runtime's own
`cannot create FST file` report; it knows them only there and each failed step
is one `fprintf`. Every other runtime diagnostic is also one stdio call: multi-part
messages (severity tasks, assertion failures, `$finish`/`$stop`, memory-file
diagnostics, the coroutine backtrace, whose frame without a descriptor name, the
shared root of a body class, is named after the running process) are
assembled in an `llg_report_t`
(`llg_msg.h`; inline buffer, heap growth, truncation instead of abort)
and written with one `fwrite`. Every runtime message goes through the reporter
in `llg_msg.h`, which renders the layout of `llg_msg_layout.def` (shared with
the host, `src/core/report.rs`) with an id from `llg_msg_ids.def`
([catalog](../../../docs/messages.md)); status lines, severity tasks and
assertion failures add the design scope and time from the compile-time site
string (scope, U+001F, `file:line:col`). A message whose check can be turned
off or whose limit raised says how in the layout's hint field
(`llg_msg_hint`, `llg_msg_append`): index-check stops, timing violations, a
refused `$system`, sequence and solver budgets and a VPI plugin without the
object catalog. A simulator-generated severity failure (empty `%m` scope)
carries its hint after U+001E in the text; the runtime splits it there, and
never splits user severity-task text. Container warnings and internal aborts
carry no location: passing one would cost every operation. Each unit counts its
messages and `llg_rt_cleanup` prints the `SIM-000` summary when a warning or
worse occurred. Error paths only; `$display` output is untouched.
Separate hierarchy components with ASCII 0x1f and reversibly encode punctuation to
avoid escaped-name collisions. Keep libfst internal parallel mode disabled;
waveform builds require `Threads::Threads`, not C11 threads as the Windows
boundary. Bundled zlib: [readme](readme.md#embedding-and-build); never reintroduce
`find_package(ZLIB)` or a system zlib link. Preserve GTKWave provenance and
official-reader self-tests.
