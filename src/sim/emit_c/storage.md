# Emission: storage, native boundaries and captures

## Storage, references and publication

`owned/frame_cells.rs` proves local descriptor eligibility from typed IR and
callee effects before emitting any procedure storage. A non-escaping packed,
real or native local registers an intrusive `llg_value_scope_t` and an empty
value cell in the coroutine frame (including zero-resume procedures and
resume-free inner blocks), or in the outer C scope of a frame-less function. Required frame fields
remain live through common-return unwinding; sibling overlays may reuse them
only after all registrations in the preceding scope have ended. Initialization
and registration still occur at the original declaration, preserving LIFO cleanup.
A heap-backed native local of a C-stack body that no later line names gets a
`(void)sizeof` use after its declaration (`Frame::body`), as coroutine
declarations do in `resolve_local_uses`, so `-Wall` model builds stay quiet.

A variable lowering gives a static nonblocking shadow
(`IrModel::nba_shadows`, `codegen/lowering/statements/nba_shadows.rs`) is
declared with one `llg_nba_shadow_t` named after it
(`model/storage.rs`, `nba_shadow_name`), released by
`llg_model_storage_destroy` after the runtime cleanup unlinked it. Its
untimed nonblocking updates are `llg_nba_shadow_v` (a value of 1 to 64 bits,
by its words, with the variable's address for the in-line compare),
`llg_nba_shadow` (a wider one, or the exact result of a narrow tree) and
`llg_nba_shadow_selected` (`owned/stores.rs`, `Target::shadow`); any other
store into it fails generation, because lowering gives a variable a shadow
only when every write of it is such an update. An array whose cells keep
shadows (`IrModel::nba_element_shadows`) is declared with a zeroed table of
`llg_nba_shadow_t` under the same name, released by count after the runtime
cleanup: one entry per cell (`IrElementShadows::All`), or one per cell that
has a writer of its own (`IrElementShadows::Cells`, an array every write of
which selects a constant cell). An update of a cell is
`llg_nba_element_shadow_v` (by words), `llg_nba_element_shadow` or
`llg_nba_element_shadow_selected` with the cell's entry and the cell, inside
the index guard: in a table of every cell the entry is indexed by the cell's
offset in the array, in a table of written cells it is the constant entry
generation finds for the constant index (`IrModel::nba_cell_shadow`), which a
shared body takes from its instance record like any literal. A run of
consecutive cell stores (`owned/dense_cells.rs`) does not take such an
array's nonblocking updates.

NBA destinations, all address/ref/output call actuals and local wait dependencies
keep heap cells. Typed binding names identify cells; never infer eligibility from
generated C. An unknown expression/statement form fails closed for every local
of the lexical scopes that hold it (`CellEligibility::admits`, keyed by the
declaring `IrStmt::DeclLocal`): a form names a local only inside the local's
scope, since automatic variables have no hierarchical names (IEEE 1800-2009
6.21; the frontend rejects such references), and every statement list the
proof takes as a scope is at least the C block the emitter binds its
declarations in. A declaration inside an unknown form is never reached, so
never admitted. The locals a frame declares itself (formals, call
temporaries, captures), native locals and every local of a VPI catalog model,
whose applications reach the automatics of task and function frames, keep the
procedure-wide rule (`CellEligibility::permits`). Displays, severity tasks,
string formatting and enum names take values and are proven. Context-free read-only event evaluators qualify only after scanning
their typed reads and wait dependencies; observed cells remain heap-backed.
Captured evaluator contexts, fork captures, clocking, sampled/assertion operations,
force/inertial registrations (whose fixed-array sources register element or
contents change markers), mailbox delivery, VPI, DPI and dynamic dispatch,
monitor/strobe and deferred assertion readers are currently unproven. Spawning
callee effects also fail closed. A new admitted form requires an explicit
descriptor-retention argument and tests. Expression temporaries and runtime
helper scopes keep their existing heap path.

A blocking whole or selected write to a packed local in a proven frame cell
is `llg_ba_local` (`Frame::blocking_store`; a whole write of 1 to 64 bits is
`llg_ba_local_v` with the value's words): what the proof excludes is every
observer of the cell, so the runtime stores the value under the region rules
of `llg_ba` and publishes nothing. Heap-backed locals, every other target and
all locals of a model with the VPI catalog (whose automatics an application
can reach) keep `llg_ba_from`. A body that runs only in the Active region (a
clock domain or combinational member, a run outlined from one, or a plain
function only such bodies call: `execution::MemberFunctions`) of a model
without an asynchronous `accept_on`/`reject_on` stores such a local in line
(`Frame::active_locals`): no region there is read-only and no abort condition
needs the change, so the store is `llg_nv_store_words` (a wide or legacy
value: `sv4_copy`).

A proven cell that owns nothing (below) is a word cell (`Frame::word_cell`):
its declaration, initializer, formal copy, return value and every read of a
temporary or a narrow tree take its words, and a routine that reads it by
descriptor in such a body gets a pooled copy (`Frame::local_read_address`),
so its address reaches no routine and the compiler keeps a loop counter in a
register. A word cell is a pooled slot that its block releases
(`Frame::plain_frame_cell`): in a coroutine a C local while no resume point
lies in the block, else a frame field, named by its address without a pointer
of its own, so neither frame grows with the number of blocks that declare
locals (`tests/fixtures/sim/stack_bounds/block_locals.sv`). A C-stack frame
pools its wider cells and their scope nodes the same way (`Frame::frame_cell`),
as it pools its region marks (evaluation.md, value-scope regions): its native
frame holds the cells live at once, whatever number of blocks declare them
(`tests/fixtures/sim/stack_bounds/function_block_locals.sv`).

A proven packed local of at most 64 bits or real local owns no memory on the
compact descriptor, so outside a VPI catalog model its frame cell registers no
scope node (`Frame::cell_owns_nothing`): nothing reaches it by address (the
proof), its stores are `llg_ba_local` or, for a real, a write no observer
watches, and no exit path has anything to release. Wider packed, string and
handle cells, every cell of a catalog model and every cell on the legacy
descriptor keep their nodes. Outside a catalog model a packed cell's node stays
out of the runtime exact-pointer index and skips the clocking forget at release
(`llg_value_scope_register_cells`, `Frame::frame_cell`): the proof excludes
every retainer, and its writes neither publish nor pin. The index includes
every other registered cell. Scope end destroys
payloads and forgets the R1 clock history of indexed cells before
unregistering/reusing intrusive storage; intrusive end with an outstanding retain is a fatal contract violation.
See the [runtime retainer inventory](../rt/scheduler/readme.md#frame-resident-cells).

### Narrow owners

A value of 1 to 64 bits costs its native operations and one descriptor store
(`owned.rs`, `owned/stores.rs`, `owned/narrow.rs`):

- Whole stores of 1 to 64 bits into a shadowed variable or cell, a
  combinational member's output or a proven local take the value
  by its two words (`Frame::words_consumer`, `rt/value/class.h`): the
  shadow, member and local entries compare the words with the target's and
  store them without touching its width and sign, which stay those of the
  type (the static shape). A narrow tree calls the word entry from its
  native branch and the descriptor entry from its exact one (evaluation.md,
  "Narrow trees").
- A driver's store into a plain net group (the whole net, a bit, a part or
  an indexed part, `Frame::assign_net_bits`) names the select's low bit, a
  literal where the position is a known constant, else computed from the
  index's words in line (`Frame::store_low`: `llg_nv_bit_low`,
  `llg_nv_part_low`, INT64_MIN for an unknown index), and the part's width,
  so no select plan is built.
  Each site holds one call of one form, chosen by a static fact of its
  value: `llg_net_store_bits_v` with the words of a known constant or of a
  narrow tree whose native rendering needs no test, otherwise
  `llg_net_store_bits` with a descriptor, which a narrow tree fills from both
  its branches (`narrow_consume_assigned_once`), a wide tree binds
  (`llg_class_view`) and storage is read through in place. Bits of at most
  64 at a known position wholly inside the net take `llg_net_store_in_v` and
  `llg_net_store_in`, the same forms without the window. Instance bodies
  share with the low bit as a record field (`model/sharing.rs`).
- A blocking store of 1 to 64 bits into a bit, a part whose bits do not
  reverse, an indexed part or a one-step packed select of a variable, a
  local, an array cell or a combinational output of any width
  (`Frame::assign_bits`, and `Frame::store` for the targets other
  statements write) takes the same low bit and the value's words:
  `llg_comb_store_bits_v` for a member's output, `llg_ba_local_bits_v` for a
  proven local, `llg_ba_bits_v` otherwise, with the effects of the whole
  store of the updated value. The runtime clips the bits to the target
  (11.5.1) and writes them in place, so neither a select plan nor a copy of
  the whole value is built. A narrow tree with a pure target hands its words
  to the store from both branches (the exact one reads its result's words);
  otherwise the value is evaluated before the index, as every store orders
  them. A wider select or a longer packed chain keeps `llg_ba_selected`
  (`llg_ba_local_selected` for a proven local) with the selection plan,
  which writes a wide target's bits in place; into a narrow target the
  emitter sets the bits in a clone of the whole value and stores it.

- On the compact descriptor a temporary or kept conditional value of at most
  64 bits owns nothing, so its destroy is not emitted
  (`Frame::owns_nothing`, the same test `cell_owns_nothing` makes for
  cells); the slot's next user overwrites it and the frame's temporaries
  scope destroys whatever is left at exit. The legacy descriptor owns heap
  planes and keeps every destroy.
- A whole packed element read as an operand (`Frame::borrowed_cell`) is the
  cell's address, or while an index is invalid the address of the model
  constant holding the element's default (SV 7.4.6), instead of a copy; an
  index is converted from its operand in place. Constant in-range indices of
  every packed array select the cell at generation time. A right-hand side is
  borrowed past its target when rendering the target only reads values
  (`cell_target_reads_only`: an element of a dense array with indices free of
  effects); a sparse array's cell may be added on write, which can move the
  others. Without a constant pool, or for a one-word element in an instance
  body, the read is an owned temporary: a whole read of 1 to 64 bits puts the
  cell's words into it, or the default while an index is invalid
  (`Frame::read_target_bits`, `Frame::put_words`), and only a mixed-state
  aggregate element (`element_uninitialized`) or a wider one is copied.
- Borrowed storage keeps its type's shape (`Value::shaped`: signals, cells,
  locals, formals, sampled images and model constants; not the temporary of
  a tree leaf or a class view), so a narrow one tested as a condition takes
  its truth from its words in place, a known 1 bit, as `sv4_to_bool` does
  (`Value::truth`, `Value::unknown_truth`), without copying the descriptor
  or testing its width.
- A local initialized from a known literal is one `llg_nv_put` of the word
  the store's cast gives (`narrow::known_initial`); without an initializer it
  is one in-line store of X or 0 (`Frame::default_into`, `llg_nv_put_x`).
- A declared two-state local of at most 64 bits in a proven cell of a model
  without the VPI catalog (`Frame::two_state_cells`) is read by narrow trees
  without its unknown-plane test. Its declaration and `store` are its only
  writers, and both convert to two states; `check_two_state_store` fails the
  generation of any store that did not.

In a VPI catalog model a subprogram with frame automatics (decision A19-D76)
keeps an activation array of their cell addresses (`_llg_vpi_autos_<n>`, C
stack or coroutine frame), stored where each formal or top-level local is
bound; a real fixed-array local stores its `double` array when declared
(A19-D83). The frame ends (`llg_vpi_frame_exit`) before any scope end or jump
releases the scope holding those locals, so the runtime never reads a
released cell (decision A19-D78); outlined runs hold no such locals.

- Alias visible cells have independent owners, canonical dependency addresses and
  explicit startup/close. A view whose bindings map its whole width onto one
  run of one group slot (`IrSignal::net_view_part`) has no storage, part
  array, descriptor initializer, storage-table entries or start value: it is a
  zeroed `llg_net_alias_t` plus one `llg_net_view_t` row of the model-wide
  `llg_net_views` table, which `llg_net_views_start` configures, binds and
  starts from its group in one loop (`model/storage.rs::render_net_views`);
  a start value written to such a view's storage after the bind never reached
  it, so its `SetScalar` init step is dropped. Other alias parts are run-length rows
  (`model/storage.rs::render_alias_parts` docs); the runtime refreshes and writes each run as one part
  select. A net change rewrites only its own parts of an alias whose parts cover
  its width (`llg_net_alias_ref`), so a vector split into per-bit nets costs one
  part per change; other aliases are rebuilt whole. A ranged publication of a
  wide group shared by many per-bit views rewrites only the parts that read the
  changed bits (`llg_net_alias_span`). Alias/stochastic publication temporaries must be
  registered; alias reads are pure. Sequence-local writes remain private.
- A net-array cell that stores a plain group's value (`IrNetArray::stored`,
  `IrNetGroup::stored_cell`) is array storage like any cell: its signal and
  the signals aliasing it have no declaration or storage-table entry
  (`IrModel::cell_stored_signals`), the group has no `llg_net_t` row, and the
  cell starts X after its array's z fill (`stored_cell_runs`).
- Packed formals resolve through current activation bindings, including callbacks,
  never synthetic model globals. Input mutation is private; ref writes clone/update
  the selected parent and publish immediately. Capture output indices once for
  copy-back; retain const/NBA lifetime rejections. Convert two-state members before
  subsequent missing-index X fill and preserve neighbors.
- Build ref descriptors from typed LHS plans, not legacy address strings. A member
  or packed chain of a flattened array element is an `LLG_REF_VIEW` over the whole
  element, whose selectors bind once with the parent. Register
  LIFO call scopes through copy-out and cancellation. Queue references pin cell
  identities; removed cells detach from queue structure and remain independently
  writable while pinned. The queue's ref list is borrowed, not a second owner.
- `PackedChain` plans contain numeric coordinates only, not owner pointers.
  Evaluate/refine/destroy each index independently and preserve intermediate
  clipping. Invalid unpacked roots supply defaults before inner packed X/no-write
  rules. NBA issue captures masks/values, never an escaping plan pointer.
  `LLG_REF_PACKED_PLAN` is a synchronous borrowed scanner target: do not forward
  it as a retained ref or register it as a pinned queue cell.
- Runtime memory-view selectors are evaluated once into registered owners; validate
  physical view/strides before writes. Fixed folds seed from the first mapped
  value, release per-iteration owners, and bound slots by expression complexity,
  not element count. Include those slots in the explicit frame layout.
- Tagged access checks register expected-tag/equality values, release them before
  the C branch and preserve source diagnostics. A tagged-member NBA also passes
  each guard's issue-time receiver plan to `llg_nba_tagged_selected_after`, so
  the commit re-checks the tags (SV 11.9, Q03). Retag signed native projections
  in both valid and invalid cases. For `inside` array leaves, change the runtime
  value's signedness before wildcard comparison, not metadata alone.
- Writable callback leaves must all be proven private. Never allow external refs,
  net/scheduler writes or NBAs through this path.

A reader of an array cell at a constant index waits on the cell itself:
event waits, force expressions, `$monitor` reads, members and
virtual-interface cell waits all name the cell, so an array has no per-cell
change markers. A dense array whose cells some wait names this way
(`IrArray::cell_waits`) is listed in `llg_late_cells` and registered with
`llg_cells_settle_late`, so the waiters of its cells still wake after those
of other storage in a check, where the per-cell markers woke them. An array
keeps a contents marker only
when something waits on it as a whole (`IrArray::contents_marker`, decided on
the optimized model by `codegen/lowering/array_markers.rs`: an
`IrDependency::ArrayContents` anywhere, or a virtual-interface storage slot).
Such an array declares `<array>_llg_contents_dep`, binds every dense or real
cell to it at start and hands it to `llg_fixed_array_init` for a descriptor;
any other array declares none and passes `NULL`, so a cell write publishes
nothing array-wide. Every rendering of the marker goes through
`model::contents_marker`, which fails for an array without one. A constant
in-range selection of a descriptor emits its linear index directly
(`Frame::array_cell`).

A combinational member stores the cells it selects at a constant index as
its outputs (`Frame::comb_output_array`): a dense packed cell of model
storage that no net, nonblocking shadow or descriptor keeps is written
through its own address (`&<array>[<cell>ULL]`, no pooled pointer), the
description names that address, and the store is the member's
(`llg_comb_store`, `llg_comb_store_v`, `llg_comb_store_bits_v`). So
`assign s[j+1] = f(s[j])` in a generate loop, or an output port connected to
an array element, marks only the members that read the stored cell and,
while nothing else observes the cell, opens no change record; a cell with
a contents marker, a waiter or another observer is published by the
ordinary write (`comb_store_published`).

The storage defaults begin by noting the model's static storage
(`llg_storage_span`, `llg_storage_span_pointers`): every storage table, single
object, dense array and its contents marker, net and alias. A storage within
their envelope finds its wait-source row through a direct link
([scheduler](../rt/scheduler/readme.md)).

A sampled expression selects a descriptor cell through
`llg_fixed_array_sampled_peek`, and `llg_model_sampled_arrays` flags each
array the rendered model reads that way (`llg_fixed_array_sampled`). A flagged
array saves a cell's old value on its first change of a time slot, keyed by
index, and keeps one whole image if the slot replaces its default. A direct
(dense) array that a sampled expression selects carries `IrArray::sampled_image`
(set by `assertions::mark_sampled_cell_arrays` after lowering): the model
declares `<array>_llg_sampled`, `llg_model_assertions_init` points it at the
runtime image `llg_sampled_cells` returns (a row of
`llg_sampled_register_cell_images`), before any history domain reads its
initial value, and a sampled read indexes that image (`Frame::array_cell`).
The runtime copies every cell of the image in each Preponed region. Arrays with
no such read pay nothing.

## Native boundaries

String inputs are copied; reserve return ownership before argument scopes. Check
cancellation before copy-out. Native ref descriptors borrow addresses, not string
allocations. A native record `ref` formal bound by a specialization
(`IrCallArg::NativeRefBound`) receives null value and companion parameters
that its body never reads. An input event formal is a by-value `llg_event_t` (frame field in a
coroutine callee) holding the object the actual named at the call: the caller
snapshots `{ p ? p->object : NULL }` and the callee binds a private handle copy
(`IrEventRef::Formal`), so rebinding the actual or the formal cannot move waits.
A string, handle, record or packed element or member actual
(`IrCallArg::ElementRef`) acquires an `llg_native_ref_t` at the call, in a value
scope that ends with the call or its cancellation; the formal gets the
reference's stable address and, for a handle, its marker (a packed leaf gets an
`llg_ref_t` over the leaf in that scope), so the callee's code does not depend
on what it is bound to. A record element with queue or dynamic-array members also
gets call-owned companion containers, one per member, each mirrored to the
member's nested slot by `llg_native_ref_mirror` from its own scope object, so
unwinding detaches it before the container goes (`IrElementRef::companions`). A
member of a subroutine record instead passes the record's own companion, chosen
among the candidates by the run-time positions, or an empty call-owned
container when none matches (`IrRefCompanion::Root`); below a member array the
record holds in its own slot it is mirrored like an element's; a statement
that changes that slot through an alias (`IrContainerStmt::TouchValue`)
reloads its mirrors (`llg_native_ref_slot_stored`). A
run-time index into a module-like record picks among the leaves' stable
addresses instead (`IrElementRoot::Leaves`); for a whole record element, a
statement call lowers once per element (`lower_per_record_element`). A `ref` event
formal bound to a class event property takes the address of its object's slot
(`IrCallArg::EventSlot`), which holds the one `void*` an `llg_event_t` holds; the
same type on both sides keeps this within ISO C aliasing. The callee's frame is
an interior collector root for the object, and a changed slot publishes the
object's handle marker when the call returns.
Generated code holds only the formal's address, so a store through a writable
record `ref` formal tells the element's container itself. `access_address` and
`native_value_address` note a pending `llg_native_ref_value_stored` for every use
of a leaf or the root; reads opt out through `read_lookup`, `native_read` and
`native_value_read`, so a new store form publishes without any change here. The
pending publications go out where the statement ends, and at once after a
`Mutation` or a call, whose enclosing statement may loop or suspend first. A
binding of a member through `ElementRef` publishes through the retained
reference instead, at each store of the callee. A subroutine record whose
members a call binds through retained references, directly or after the
record passes whole to a `ref` formal (`IrNativeValue::ref_rooted`), notes
the same publication with its own address for every store into it, so the
references inside it see the owner's stores. With index checks on, an
`ElementRef` whose element, or any run-time position below its root, selects
nothing stops at the call (`IrElementRef::stop_unselected`, tested on the
bound reference).
Only open-array DPI imports and tasks waiting on a native record `ref` formal
are templates that are never emitted (`IrFunc::inline_expanded`); a task whose
event control reads a `ref` formal also emits per-signal specializations
(`CallShape`). A typed body waits on a real `ref` formal through its cell, on a
packed one through `llg_ref_wait_spec`/`llg_arm_ref_dependencies` (which expand
the descriptor into the leaf markers of the storage it selects; retained
container cells carry their container's contents marker), on a string `ref`
formal through its `llg_string_t.dependency` and on a handle `ref` formal
through the marker parameter `d<idx>` that follows `r<idx>` (a native record
formal of a watching specialization has one after its companions, from
`llg_native_ref_watch`, its own `d<idx>` when forwarded, see
`IrFormal::record_marker`) (`handle_marker_param`): the caller passes the module handle's
`<name>_llg_dep`, the object's `llg_class_handle_dependency`, its own `d<idx>`
or a fork-shared handle's `llg_frame_opaque_marker`, else NULL. Stores through
the formal publish that marker at the store (`Frame::handle_store_marker`). A
class string property actual of a waited formal gets its marker before the call
(`observe_class_string_property`); an observed fork-shared string's frame owns
its marker (`IrStmt::SharedString::observed`).
Concrete interface members retain their actual member address.

Container operations evaluate operands in order, register borrowed string keys and
item snapshots, compute all mapped results before publishing, and destroy consumed
intermediates before notifications. Detach consumed keys only at final use. Class
receivers evaluate once before arguments; use typed nominal headers, never casts
between unrelated structures. Class objects are collected (SIM-018): allocate them only
through `llg_gc_alloc`, keep `llg_gc_header_t` first in `llg_class_object_t`,
and make the class type's trace visit every handle, chandle, container and
native-record property. `llg_model_gc_register` (called right after runtime
initialization) registers static handle and container roots, payload tracers
for every container drop type and per-descriptor frame maps. A frame map lists,
per resume state, the `void*` handle fields and object-addressing pointer
fields declared on the live block path before that state
(`FrameLayout::compute_gc_map`); every new resume form must go through
`owned.rs` `resume_state` so its state is recorded. Recursive function
coroutines run synchronously inside a turn and need no frame map. Automatic chandle cells use
the `llg_gc_handle_cell_drop` destructor tag so value scopes trace them.

Mailbox payload capture follows all user operand effects. Remove a consumed node
before callbacks; peek clones. A blocking get into an `AtDelivery` target
(lowering marks whole storage that stays valid for the wait, and class handles) wraps it
in `llg_mailbox_delivery_target`, and the runtime writes it at the put (AB-O3).
A handle destination with a change marker is wrapped in
`llg_mailbox_published_target`, so the runtime publishes a changed handle
whenever it writes it (sync, at the put, `try_get` or on resume).
Any other blocking get emits `llg_mailbox_delivery_take` with the same destination
right after its arm, so a suspended get writes only live storage on resume. Never cast an integer to a target pointer.

DPI-C export entries, thunks and string lifetimes: `model/dpi_exports.rs`
module docs; thunks convert with the import layout helpers and call `<fn>` with
`depth + 1`. A column-layout record crosses whole: its columns are extra C
parameters of `<fn>` (`record_columns` of the import or export) that the thunk
joins into and splits from one payload, so foreign code sees one structure. When
a model has any context import or export, every import thunk brackets the
call with `llg_dpi_import_enter/leave`; every import call site sets
`llg_dpi_next_site` just before the call (decision S41-D3), and an
uninstrumented thunk clears it after the call. Context imports carry the effects of
every exported body (`EffectSummaries::of_running`), so cancellation
checks follow them. When an exported task can consume time, a context
imported task is a coroutine shim (ADV-018, `model/dpi.rs`
`render_dpi_context_shim`): its renamed thunk (`<fn>_fcb`) runs on a foreign
call context and returns right after the foreign call when the process was
killed; the waiting export's thunk fills the task's (possibly shared) frame
type on the chain arena and the shim runs it with `LLG_CO_CALL_ARENA`.
A DPI import formal outside the packed payload (an aggregate with real,
shortreal, string or chandle leaves; a dynamic array actual of an open array)
is the native value, real cell array or container the caller made for the
call (`model/dpi.rs` `Transport`); the thunk converts it to its C-layout
buffer and, for an output or inout, back at its publication step, and the
caller's ordinary copy-out writes the actual.
DPI input strings remain borrowed for the call. Snapshot the foreign return and
all string outputs before the first copy-out or input destruction, preserving
aliased foreign pointers. VPI argument arrays borrow registered slots only for
one call. File-input/plusarg source and format snapshots plus selected targets
remain owned across callbacks.

## Container storage names

Name containers only through `Frame::container_name`: a model-global
container is its C variable, an activation container is the frame binding made
by `Declare`, a container formal or a call operand (`(*ptr)` into a value-scope
object created by `new_container`), and a class property container is
`llg_class_field(_this, ...)` storage inside that class's methods, or
`llg_class_field(<receiver>, ...)` for a receiver-qualified alias
(`IrContainer::receiver`, a plain handle read rendered without statements).
Fixed-array properties start their storage when the object is created
(`llg_dyn_fixed` for packed elements, `llg_dyn_value_fixed` for value
elements); both store their elements on use above `LLG_VALUE_DENSE_CELLS`.
Item paths into a value step through `native_values::item_path`: a fixed
level above `LLG_DENSE_FIXED_ARRAY_CELLS` (`ir::fixed_cells`) is reached by
`llg_value_cells_at` for a write and `llg_value_cells_read` for a read.
Activation containers have no change dependencies, so waits and monitors on them
reject; a monitor leaves out a helper's container formals, whose actuals it reads. An `IrDependency::NativeAccess` renders its receiver
with `quiet_receivers` (no null report: `llg_class_field_quiet`,
`llg_vif_member_quiet`, `llg_vif_nested_quiet`) and arms on the field/member storage or, for a handle
property, on the object's lazily allocated `handle_dependency`, which
`llg_class_handle_store` toggles on a changed blocking store (in-place writers
— task output copy-out, mailbox `get`/`peek`, task-form `$cast` — compare
the slot before and after and call `llg_class_handle_published`, as module
handles toggle `<name>_llg_dep`; see `Frame::handle_store_publish`), or, for a string
property, on the marker `llg_class_string_dependency` installs in the string
itself (so every changed `llg_string_move` toggles it; freed with the object
and an interior collector root while armed); a null receiver arms on the
never-changing marker. Calls give every container formal fresh storage and
copy back outputs after the cancellation check, like native values.

## Streaming and event captures

Snapshot a stream RHS before unpacking. Evaluate/check/publish targets in stream
order; later blocking `>>` selectors may read preceding unpacked fields. A `<<`
unpack without a resizable target resolves every fixed selector first, consumes
that many leftmost source bits and reorders only those. Nonblocking streams have
fixed targets only, evaluate selectors at issue and queue each element. Check
available source size before each component's writes, retaining valid in-range
writes on bounds error. Fixed selectors follow declared storage order; dynamic
containers use ascending storage indices. Registered loop indices are destroyed
each iteration. Image-represented fixed targets (refs, locals, members, rows) take
one read-modify-write when blocking and per-element selected stores when queued;
out-of-range source elements stream the element's default-uninitialized value,
and descriptor sources read cells through `peek`. Mixed-domain image elements
convert their two-state runs on the selected segment before any element write.
Descriptor stream operands build a runtime-length source list: empty runtime
selections are skipped, `Selected` windows share owner ranges/cells plus the
element default outside the bounds, `Dense` views and `Packed` values become
scratch cells, and nested streams are lazy images. StreamToFixed left-aligns/
zero-fills and diagnoses oversized inputs. Composite call/ref targets retain exact
layout descriptors.

Evaluate capture values before publishing frames. Synchronous joined forks may
alias registered parent numeric cells until every branch completes. A branch
binds an aliased packed capture under its capture name, its initializer's local
and `IrCapture::alias` (the declaring subroutine's local, which element reads
in nested branches name). Register all
fields of a multi-event context before the first evaluator call: shared context
pointers require one retain per descriptor field, not per distinct pointer.
Fork captures of input event formals use `StorageKind::Event` and a typed
`EventCapture` initializer. Synchronous joins borrow the parent handle through an
opaque slot, preserving rebinding across siblings; the handle stays in the live
parent coroutine frame until all children complete or are cancelled. Detached
joins copy the event object into the slot and bind a private `llg_event_t` in the
branch. Nested forks use the same ownership rule; event objects remain valid
until model teardown.
A `join` branch reaches a packed, real, string, event or handle `ref` formal
of its subroutine through an owned opaque capture whose initializer is
`FormalRead(index)`: the slot holds the formal's descriptor parameter (`rN`),
which the branch rebinds under the same name and type, and the branch frame
takes the subroutine's formal table (`Frame::formal_function`), so formal
reads, stores, selects and waits emit unchanged. The subroutine waits for every
branch, so the descriptor outlives them. A handle or event formal's second capture, the
same `FormalRead(index)` in the next slot, carries its change marker parameter:
the fork stores the caller's marker (NULL for an actual no other process can
name) in one holder frame slot per formal that every branch aliases, and a
branch binds the marker parameter to that pointer or, when it is NULL, to the
holder's own marker (`llg_frame_opaque_marker`), so sibling branches' stores
and waits meet. A process handle `ref` formal binds the same way; a store
through it (`llg_process_assign` on the caller's counted slot) publishes the
marker when the handle changes, like other handle stores.
A `ref` event formal is its `llg_event_t*` alone unless the model binds a class
event property to a `ref` formal and some wait reads such a property's identity.
Then every writable `ref` event formal also takes `d<idx>`
(`IrFormal::event_marker`, model-wide so overrides and forwarding agree): the
object's `llg_class_handle_dependency` for a property, its own `d<idx>` when
forwarded, else NULL, and `IrStmt::EventAssign` publishes it when the object
changes. An output or inout event formal the formal is forwarded to assigns
its own handle back at its return, and that call site publishes `d<idx>` when
the object changed. The call binding the property also compares the slot at the
return, which only rechecks a wait the earlier publication already ended.
