# Runtime: values and native owners

Value ABI numbers, the legacy `sv4_t` layout and the ownership rules (borrowed
inputs, owned results, `SV4_EMPTY`, containing-object destruction, registered
scopes, no cleanup attributes/VLAs/alloca) are in
[value/facade.md](value/facade.md) and [value/ownership.md](value/ownership.md);
scope-index pointer rules are in the `scheduler/value_scopes.c` header.
Never retain struct copies across move/replace/destroy; retain lexical cells only
as long as queued/ref users require them.

Value classes (`value/class.h`, chosen by `emit_c::owned::value_class`):
a packed value of 1 to 64 bits moves through the hot stores as its two VPI
words (`llg_nba_shadow_v`, `llg_nba_element_shadow_v`, `llg_ba_local_v`,
`llg_comb_store_v`, `llg_net_store_bits_v`, and for a part of a target of any
width `llg_ba_bits_v`, `llg_ba_local_bits_v`, `llg_comb_store_bits_v`, which
clip it to the target with `llg_nv_window`); wider values, and a narrow tree's
exact result (X or Z possible), take the descriptor entries. A plain net
group's driver store takes one entry per site (`emit_c/owned/stores.rs`,
`assign_net_bits`): the words where its value is known to be exact, else the
descriptor (`llg_net_store_bits`), which a narrow tree's two renderings both
write; the runtime compares, marks and sets the stored range on the words of
the net (`llg_nv_range_a`, `llg_nv_range_b`, `llg_nv_range_put`).
A wide value (65 to `LLG_CLASS_WIDE_MAX_BITS` bits) stays a descriptor in
storage: the A plane out of line, the B plane only while it holds X or Z.
Generated code computes a wide tree on the A words with the kernels of
`value/words.h` into the scratch `llg_class_words` and hands the result to
a store through `llg_class_view` (`LLG_WV_BIND`, a borrow); every runtime
store reads or copies its value before it runs a callback, so no two trees
use the scratch at once. The publication of a wide write reads pooled
snapshot words (`sig_write_at`, `sig_write_selected`), a selected store of a
wide variable updates its bits in place (`llg_ba_bits_v` and
`llg_ba_local_bits_v` for 1 to 64 bits by their words, `llg_ba_selected`,
`llg_ba_local_selected` with a plan for wider ones), change records wait on free lists by word count
with their old-value words (a miss takes an idle record of another count
before it allocates), and an alias view of nets compares its parts with its
visible value and composes a wide rewritten value on plane words (`nets.c`,
`llg_net_alias_compose_parts`).
Storage and locals keep their type's width and sign after
`llg_model_storage_defaults()` (the static shape): those entries store words
without touching it, and `LLG_CO_DEBUG` aborts on a store or a read by words
that breaks it.

UDP row scans: `sv4_udp_eval` (contract in `value/backend.h`) is used only for
definitions above the emitter's dense-index limit. Dense-index evaluation needs no
runtime operation beyond the bridge's `llg_sv4_state` and `sv4_fill`.
`value_sources` embeds `value/udp.c` in facade order. Sequential UDPs need no
runtime operation: the generated model owns their next-state tables, step
functions and per-instance state records.

Keep `llg_value` scheduler/coroutine/waveform-independent, parity with `core::elab`,
X/Z distinction, actual-width arithmetic/conversions and partial-select X fill.
Array- and record-conditional helpers borrow inputs and return independent
owners with leaf defaults. Strength resolution retains both X endpoints, strict
opposite-endpoint dominance, neutral Z and wired-AND/OR tie rules; pull/supply
biases are sources. A highz endpoint makes an X contribution one-sided (L/H).
Net layout from shapes and pools: `llg_net_layout` docs in `llg_rt.h`.
`llg_net_t.strength` (scheduler `nets.c`) is an optional per-bit strength view
for `%v`: the hull of every level choice, published after the value (with a
pending net delay, at the delayed commit), forced bits at strong; nets without
it pay one NULL test per resolution. Query counts ignore X/Z except isunknown. Numeric/time
conversion rules belong to lowering/value APIs, not host int/long assumptions.
Random streams: `llg_random.h`, `llg_rng.c` and `llg_rt.h` comments and the
readme section "Random streams"; keep the `LLG_RNG_V1` text pointer-free.
The constraint solver (`llg_constraint.c`, [readme](constraints/readme.md))
stays independent of every other runtime module (header contract in
`llg_constraint.h`) and draws through a callback.
Keep its BDD recursion bounded by `LLG_RAND_BDD_BITS`, the CDCL fallback
iterative and used only after BDD and rejection fail (it is not uniform,
S29-D10), every budget a named tunable, and verification on the word-level evaluator, separate from the
bit-blasted engines. Only `scheduler/randomize.c` converts packed values.

Strings clone reads, consume expression operands and replace/update mutations.
Stable callback markers belong only to persistent storage; unchanged writes do
not notify and clones carry no callback. Exclude NUL, use ASCII case conversion,
parse decimal prefixes rather than C hex/NaN/infinity in atoreal, and preserve
finite-double round trips in realtoa. Register every owner spanning callbacks;
multi-event contexts adopt each field before any evaluation, even shared pointers.

Containers require paired init/destroy. Preserve resize prefixes/default growth,
queue bounds/discard rules, ordered integral/byte-string/class associative keys, and
invalid-index default-read/no-op-write semantics. X/Z integral keys: `container/associative_arrays.c`. Both associative storages keep their entries in an `llg_assoc_tree_t` (`container/assoc_tree.c`): reach entries through its lookup, iterator and position calls, never by index, and keep no entry pointer across an insert or delete. Allocation overflow/exhaustion is fatal. Descriptor-backed dynamic
array elements use type operations; do not apply packed-only queue/associative
paths to other types. Packed `sort`/`rsort` evaluate each `with` key once, merge-sort
an index permutation without recursion, then permute data and queue element
identities in place; X/Z-key elements stay fixed. Both queue kinds keep the
elements at `data[0..size)` after a gap of `head` front-popped slots in one
block (`llg_queue_t`, `llg_queue_value_array_t`): free and reallocate the block
(`data - head`), never `data`, and keep or grow it only through
`llg_queue_gap_keeps_block` and `llg_queue_grown_capacity`. Queue refs use LIFO
`llg_ref_scope_t`: retain descriptor/cell
through copy-out/cancellation; snapshot/disconnect removed identities before
structural mutation. Destruction cannot free pinned cells, and ref lists are
borrowed. Alias reads never publish or mutate resolved storage.

String, handle, real and record elements of descriptor-backed containers (fixed
arrays included) bind `ref` formals through `llg_native_ref_t`
(`container/native_references.c`, contract in its header comment): the formal
addresses the reference's stable value, stores reach the element through the
reference's marker, and the first reference on a container interposes its
`notify` function, so element reads and mutation paths stay unchanged. Only
operations that move or remove elements call the `llg_native_refs_*` hooks;
add one to any new such operation. A marker of width
`LLG_NATIVE_REF_MARKER_WIDTH` identifies a reference in
`llg_dependency_changed`, so no other marker may have that width. A member
actual (`llg_native_ref_root`, `_item`, `_bind`) keeps the element or
subroutine record alive through its root reference and addresses the selected
leaf. A run-time index into a module-like record chooses among its stable leaf
addresses at the call and needs no reference; an index selecting none binds a
private default cell (`llg_native_ref_detached_string` and its siblings).
A record reference a task waits on is watched (`llg_native_ref_watch`): any
change of a container toggles its marker, since a notify carries no position, and
the wait re-reads the record, so only that element's change ends it. Unwatched
references cost nothing. A store into a record that roots member references
(the `origin` of `llg_native_ref_root`: a subroutine record) reaches
`llg_native_ref_value_stored` with the record's address, from the owner's own
stores and from `ref` formals bound to the record or to one of its members;
the member references inside it (also below a member another reference
binds) then publish: a packed leaf and a watched record at once, a handle or
real leaf only when it differs from what it last published, which the
reference keeps in its own `value` (a real is written again through
`store_real`, since its readers follow the cell). A container change
publishes the changed handle and real leaves of its elements the same way. A
reference's own publication is never a store through it (`syncing`).
A record some wait observes that a call binds to a `ref` formal, whole or by a
member, registers a `llg_record_watch_t` for the call (a value-scope object):
`llg_native_ref_value_stored` then also runs the watch's function on the
record's contents marker, so stores made inside the callee wake the record's
waiters when they are made. A watch counts as a live reference
(`llg_native_refs_live`), so without one a store through a `ref` formal pays
what it paid before, and the watch code is `LLG_OUTLYING` (`llg_compiler.h`).
A real element or member binds the same way (`llg_native_ref_real`); `real_write`
reports each changed cell while such a reference lives, for one counter load
otherwise, and the formal's waiters follow its `double`.
An associative array nested in a value (`LLG_VALUE_ASSOC`) keeps the storage a
variable of its type has, in one counted allocation (`llg_nested_assoc_t`), so
generated code addresses it in place. A lexical alias holds a pin: a deleted
element stays valid until the statement ends, and its writes go nowhere. A
live alias (`llg_nested_assoc_bind_live`, `llg_nested_assoc_unpin_live`)
forwards its changes to the owner as a nested sequence's does (below); its
count (`publishers`) shares the word of the 32-bit `pins`.
A queue or dynamic array nested in a value (`LLG_VALUE_CONTAINER`: an element
of a container, or a member of a record element) is the same
(`llg_nested_seq_t`, `container/nested_sequences.c`): `llg_dyn_array_t` or
`llg_queue_t` for packed elements, else `llg_dyn_value_array_t` or
`llg_queue_value_array_t`, chosen by the descriptor (`item_count` 0 is a
dynamic array, 1 an unbounded queue, above that a queue of at most
`item_count - 1` elements), so every queue and dynamic-array operation works
on the alias (`llg_nested_seq_bind`, `llg_nested_seq_unpin`) and a bounded
queue keeps its bound. The nested storage has no dependencies or `notify`:
the writer publishes through the owning container's `*_touch`. A live alias
(`llg_nested_seq_bind_live`, `llg_nested_seq_unpin_live`: a task's `ref`
formal, which can suspend) points them at the owner's contents dependency
and notifier while any live alias holds the sequence (`publishers`), so each
change reaches the owner's waiters as it happens. A null slot is
the empty sequence; an emptied one may stay allocated, and equality treats
both alike. A whole-element store replaces the allocation, so an alias bound
before it keeps the old sequence. Index paths through nested levels
(`*_get_nested`, `*_set_nested`, `*_element`, `*_extend_nested`) walk
`llg_nested_seq_value_at`; packed elements have no `llg_value_t`, so their
last level goes through `llg_nested_seq_get_packed` and `_set_packed`. A
whole write locates its element with `llg_nested_seq_write_at` (and the
`*_nested_target` helpers of each container kind), so a queue at any level
takes a write at its size as an append (SV 7.10.1).
`llg_value_item_to_*`/`_from_*` convert between a slot and a standalone
container only for whole-value moves: a native record's companion containers
and the `llg_native_ref_mirror` of a record `ref` formal.

A class key is an integral key holding the object's address with the array's
`key_class` flag set: entries sort by the rank of the object's class, read
through its `llg_gc_type_t`, then its creation serial, with null first, so
traversal never depends on an address (S07-D9). Finding a key derefs headers,
which only class-keyed arrays pay;
equal keys are equal addresses. A nested array's descriptor gives the key form
in `item_count`: 0 integral, 1 string, 2 class.

A record element's queue or dynamic-array member is a nested slot, not the
formal's companion container, so `llg_native_ref_mirror`
keeps the two equal: the companion's `notify` assigns the slot and touches the
element's container, whose interposed notify recopies every other mirror; a
subroutine record's slot has no container, so the mirror recopies the others
itself. Each change costs the member's size. Every store through a record `ref` formal is followed by
`llg_native_ref_value_stored`, which tells the element's container; it costs one
load when no reference is live and a walk of the live references otherwise.

Identity-handle elements (SIM-006) copy the handle: events, opaque objects and
borrowed chandles are never duplicated; `LLG_VALUE_PROCESS` handles are counted
through `llg_value_handle_hooks_t` (retain on copy, release on drop, a pop moves
the reference out). The scheduler installs the hooks at init and never clears
them; `event_new` creates scheduler-owned events for new event elements (Table
6-7), freed in `llg_rt_cleanup`, while missing or invalid reads yield null
(Table 7-1). `forget` runs for each packed and real item just before an items
array is freed (a record or fixed array dropped, popped, deleted or
overwritten): generated code writes those leaves in place through the
scheduler, which keys the turn's change records and clocking history by
address (`llg_value_leaf_forget`). Element
locators (`container/value_elements.c`) return borrowed element pointers valid
until the next structural change; callers write members in place and then call
the container's `*_touch`. Associative reads through an
invalid key or of a nonexistent entry warn (SV 7.8.6) unless an explicit default
is set; an element read through such a key (`aq[k][i]`), and a read
locator of the whole element (`llg_assoc_value_read_integral`,
`llg_assoc_value_read_string`: its size, a copy, a bound read alias), read the
array's default value the same way (`llg_assoc_value_read_path_integral`). A
pattern's `default:` for a nested container is built in place in that value
(`llg_assoc_value_default_slot`), and an entry a write locator creates starts
as a copy of it when one is set (SV 7.9.11). Invalid-key writes warn and do
nothing. Activation and class-property
containers run without dependencies or notification.

Fixed arrays of values (`llg_dyn_value_fixed`) above `LLG_VALUE_DENSE_CELLS`
elements store them on use (`container/value_cells.c`): pages of 16 elements
in a hash table keyed by page number, each page created by the first write
into it and initialized to the element's Table 6-7 value. Reads of a missing
position return a shared element default (`llg_dyn_value_read_at`); write
locators (`llg_dyn_value_element_at`, `llg_dyn_value_element_cell` for NBA
commits and VPI) create the page. Elements that contain an event are created
on every access, so each read sees its own event. Copies, comparisons,
membership, merges, `%p`, streams and GC tracing walk pages and treat the
positions no page covers as one default; methods, `$readmem`/`$writemem` and
DPI transport take a dense copy (`llg_dyn_value_take_all`/`put_all`), which
the array method limit bounds. The same store holds the items of a fixed
array nested in a value (`LLG_VALUE_FIXED_CELLS`, a record member or a
container element above the emitter's dense limit: `llg_value_item_at` and
`llg_value_item_read` reach an item of either fixed kind) and the cells of a
packed fixed-array view (`llg_dyn_fixed`, `llg_dyn_array_t.cells` above
`LLG_VALUE_DENSE_CELLS`: `llg_dyn_cell_read`/`llg_dyn_cell_store` per cell,
`llg_dyn_borrow_all`/`take_all`/`put_all` for a dense run).

Pending ranges of an integral descriptor array (`scheduler/fixed_arrays.c`:
row patterns, row and array copies, stream and conditional images) are
disjoint and kept in a treap by start, so finding the range of a cell, and
replacing the ranges of a written interval, take O(log n) in the number of
ranges plus the ranges removed; adjacent uniform ranges of one value merge,
and a uniform range equal to the default is not kept. A uniform range holds
its value in the array's cell type. Reads store no cell such a range covers:
`llg_fixed_array_peek` (generated code) borrows the stored cell, the default
or the range's value, valid until the array's next whole or interval write;
`llg_fixed_array_peek_read` (runtime walks) also computes an image range cell
into one shared scratch value, valid until its next call;
`llg_fixed_array_get` returns an owner; `llg_fixed_array_cells_differ`
compares two cells. `peek` stores an image range cell, whose value has no
address of its own.

Recursive equality (SIM-007) `llg_value_equality` returns unequal, equal or
unknown: a known packed mismatch dominates, strings compare bytes, handles
identities and reals numerically; `llg_{dyn,queue}[_value]_equal` compare
whole containers element-wise. `llg_dyn_value_copy_range` and
`llg_dyn_value_merge` serve fixed-array views (slices, ambiguous
conditionals); `llg_dyn_copy_range` and `llg_dyn_set_range` copy and write
rows of a multidimensional class property of packed cells. A cell of an
unpacked-array element of a queue or dynamic array (`da[k][j]`) whose element
does not exist goes to `llg_{dyn,queue}_value_cell_miss` (a whole-element
write refused by the store to `llg_queue_value_store_miss`): a queue write at
the queue's size appends, otherwise the index-check stop or, with the checks
off, the text's result (S07-D19). A descriptor-array NBA (`llg_dyn_value_nba`, delayed by
`llg_dyn_value_nba_after`, `is_values`) owns a deep copy of its payload from
issue to commit or cancellation. A write to an item inside a native value
(`llg_nba_locate_element`, `llg_nba_locate_value`, ended by
`llg_nba_locate_end`) attaches a locator to the next ordinary NBA: the element
position is fixed at issue and the item is found again at commit, so a
whole-value write in between cannot leave a dangling target; every packed,
masked, real, string and handle commit path then runs unchanged. A whole
queue, dynamic or associative array write (`llg_container_nba_after`,
`is_container`) owns a deep copy of the source from issue to commit; under a
locator it replaces the nested member slot. An event-controlled write that
has no per-leaf form (a container, a column, a descriptor array) builds its
updates at issue into a hold (`llg_nba_hold_new`, between `llg_nba_hold_open`
and `llg_nba_hold_close`), traced by the GC and freed at cleanup, and
`llg_nba_hold_release` queues them when the control fires. These requests are
for whatever NBA comes next, so a model evaluates the operands of a write,
which may queue updates of their own, before it makes one.
`llg_value_item_{to,from}_{dyn,queue,assoc,dyn_value,queue_value,assoc_value}`
move a record's queue, dynamic-array or associative member between its nested
slot in a value and a standalone container; they never notify the slot's
owner. A null slot is the empty array; an associative one also has no
`default:` value, so a slot whose array has one stays allocated when empty
(SV 7.9.11), and equality compares the defaults too.

Method result helpers (SIM-019, `container/method_gather.c`; `gather` and the
no-callback rule: `llg_container.h` comment). `llg_method_unique_positions` and `..._value_positions` keep the
first position of each distinct key in one hashed pass (packed keys hash
consistently with `sv4_same`; real keys drop NaNs and keep the first of each
equal run). `llg_*_sort_by_keys` order a receiver by one precomputed key per
element (packed, real or string), stable and O(n log n), applying the
permutation in place by cycles; a key count that differs from the receiver
size warns and leaves the receiver unchanged. `llg_{dyn,queue}_value_copy_from_*`
copy between a descriptor-backed dynamic array and queue.

Set membership over descriptor-backed arrays (`container/membership.c`) walks
every nested level in one call and compares the leaves with a borrowed
selector; generated code compares the elements of packed containers itself.

## Item locators

A run-time index below a value tree (`r.a[k]`, `nb[1].e[k].s`) reaches its item
through `IrChandleExpr::ItemElement`. Generated code calls
`llg_native_item_position` for each array level and combines positions with
`llg_native_item_step`, so one site has the same code for any array size. X, Z or
an index outside the declared range yields `LLG_NATIVE_ITEM_INVALID`: a read sees
a default value in a value scope and a write lands in that scratch value (SV
7.4.6). A located NBA carries its positions in `IrContainerStmt::NbaLocate` and
`apply_located_nba` drops an invalid one at commit.
