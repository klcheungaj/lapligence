# Emission: evaluation and scopes

Every function that may suspend, every non-final process and every fork branch
uses an explicit POD coroutine frame and the `llg_co_fn` entry ABI. Finals
remain plain `void fn(void)` calls. Route all
typed procedure storage through `Frame::declare` (or its array/loop wrappers):
`CStack` emits the declaration in place, while `CoFrame` first registers a unique
candidate and decides its storage after seeing the complete block tree. A
candidate whose declaring block and descendants have no resume point remains an
ordinary C local; otherwise it is a frame field initialized at the original
declaration point. Coroutine arguments are frame fields. An unshared zero-resume process
keeps marks, temporaries and ordinary procedure storage on the C stack.
Intrusive nodes and cells always occupy frame fields, including zero-resume
processes: a termination check can return before runtime scope unwind. A
frame-less function declares its intrusive nodes/cells in the outer C scope,
so common-return unwinding can access them after an inner block has been left.
`Frame::line` structurally tracks every C body brace and rejects an unbalanced
body. `FrameLayout` records that exact tree, then flattens every chain with only
one storage-bearing child into one struct level. Only two or more storage-bearing
sibling blocks create deterministic `uN.bK` overlays; empty blocks emit nothing.
Under `LLG_CO_DEBUG`, poison each actual sibling-overlay struct on normal exit
and after owner unwind on a nonlocal named-block jump. Loop-break poisoning
must break before rereading the dead condition field; use the debug-only loop
exit macro. Poison completed frame payloads after common-return scope cleanup
to cover early returns. Resolve these sites only
after layout flattening: a flattened child cannot poison a struct containing
still-live parent fields. Lexical scope destruction precedes poisoning; escaped
fork/ref/NBA owners remain in their existing retained heap cells. Callee payload
poisoning precedes argument transfer and declaration initialization for both
embedded call mechanisms and arena acquisition. Preserve headers/anchor prefixes
and the populated-frame CALL macro contract. Emit all added statements inside
`#ifdef LLG_CO_DEBUG`; release emission and frame layouts stay unchanged.
Parent storage remains live and typed declarations still bind to the active raw
block before finalized paths rewrite the generated body. Do not emit a
coroutine-body structural brace outside that path or retain an overlaid field
access after its block closes.

Scope narrowing is safe because resume dispatch labels occur only in blocks
marked as containing their suspension site: dispatch never jumps into a narrowed
block or past a narrowed declaration's initialization. Cancellation, loop-control
and named-block gotos only leave lexical blocks. Keep GCC
`-Werror=jump-misses-init` as an independent check. The generated-C escape lint
may accept the address of a local declared in a resume-free block, but must reject
an address of C-stack storage whose declaring block contains a resume point.

Emit coroutine frame types callee-first, one typedef per distinct layout:
frames that render identically once embedded callee types are replaced by their
own layout group (every instance of one process or task) share one
`llg_shared_frame_<k>_t`, while a layout used once keeps `<fn>_frame_t`; bodies,
descriptors and layout assertions all name the shared type. Each storage-bearing block's polled
callees occupy ordinary members of its deterministic `union callsN`, anchored
callees use `LLG_CO_ANCHORED(T)`,
and recursive or oversized callees use `ch->arena`. Descriptor
offsets use the complete nested member path.

Recursive synchronous subprograms (`ExecutionAnalysis::is_recursive_function`)
render twice from the same body: `<fn>_co` in a `Frame::new_recursive` frame and
the plain-ABI entry `<fn>`, which copies its parameters into an arena frame from
`llg_co_sync_begin` and runs `llg_co_sync_run`. Every caller outside the
component, including dispatchers and DPI export thunks, keeps calling `<fn>`. The
coroutine keeps plain-function exits (`llg_rt_exiting`, budget and
cancellation `goto _llg_return`, `llg_current()` for `self`), numbers its
resume points as it emits arena calls, and writes its result through the
`_llg_result` frame pointer at `_llg_return`; the guard writes the result
default. Arena call sites store by-value packed descriptors, `depth + 1` and a
destination that survives the resume (temporary slot, reserved native object or
frame scalar). Dynamic calls use per-slot/method helpers returning an anchor for
a recursive implementation and NULL after a plain call or dispatch failure.
Class virtual slots with a suspending implementation
(`ExecutionAnalysis::suspendable_dispatch_slots`, SIM-011) use the same
helper from any coroutine at an arena call site; their plain dispatchers
fail instead of entering a coroutine with plain arguments.
A failed null class or virtual-interface access is fatal at once (S99-D8; a
virtual-interface failure skips the final procedures, a class one runs them,
S99-D11):
inside a statement, the owned emitter checks the access result and leaves the
process (a coroutine exit, or `goto _llg_return` in plain functions) before
the rest of the statement, and checks the exit flag after a plain or dispatched
call whose effects include `Terminate`. The checks sit on the failure branch, so
code without such accesses or calls is unchanged.
Compute conservative LP64 upper
bounds with every embedded call charged its 16-byte anchor prefix and sibling
blocks contributing their maximum rather than their sum; the named
`ExecutionAnalysisOptions::embed_limit` tunable defaults to 16 KiB and forces
larger callees onto the arena. Descriptors contain the real entry function;
numbered site tables and dispatch cases must remain one-to-one with every
emitted await or suspendable call.

Specification arrays passed to a runtime arm that copies them before returning
(`llg_arm_any_dependencies`, `_any_events`, `_events`, `_order`, `_mixed`,
`_clocking_cycle`, `_expressions` and the dependency lists inside its
descriptors; the copy contract is documented on each declaration in
`llg_rt.h`) are compound literals inside the `LLG_CO_AWAIT` arm expression via
`Frame::arm_array`: no frame field, no `memcpy`. A literal's lifetime is the
enclosing block, which covers the arm call. Route only arm arguments through
it, and only when the runtime does not keep the array or a pointer into it;
nonblocking registrations (`llg_nba_event_*_when`), `wait_order`'s result flag
and event handles the runtime resolves later keep declared storage.
Initializers are evaluated into scalars before the await, so a literal may be
repeated at several arm sites (clocking cycles).

Within each struct level, fields observed by the first generated continuation
statement after a Phase-2 suspension are emitted first, preserving declaration
order within hot and ordinary groups. The continuation probe ends at the next C
statement boundary, including the cancellation check after a wait. This is a
deterministic cache-line heuristic, not a liveness proof.

Cached C-local mirrors of frame fields: `owned/cached_fields.rs` module docs
(`_llg_temp_scope` is write-only and not a candidate). A candidate that narrowing
turned into a C local, or with a member access, also stays a frame field. Keep reload placeholders out of
`Frame::line`, which would make them the continuation probe's first statement. Add
a new cached kind only after proving it is assigned only at its declaration. The
frame lint rejects a cached local read after a suspension without a reload.

Long bodies: a statement sequence heavier than `LLG_OUTLINE_RUN_WEIGHT`
(IR nodes plus the fixed C of formatting arguments and block scopes, so one
unit renders to one or two C lines) moves runs of self-contained, non-suspending statements into `static int`
helpers that share the caller's `_llg_t` (purpose, admission rules and exit
protocol: `owned/outline.rs` module docs). Resume points, cancellation
points, body locals, formals and labels never leave the body, and bodies that
instance sharing may merge stay whole; lighter bodies are emitted unchanged.

Cancellation checks (`llg_activation_cancelled()`) follow only cancellation
points: resume points, `disable`, calls whose callee may disable (the Phase-2
`Disable` effect) or dispatch dynamically, and the exit of a named block that
was left through a check. Only `llg_disable_target` sets an activation's
`disabled` flag, so nothing else can cancel a running process. A check straight
after a call, an await or a leaf statement covers its points; compound
statements re-check at their end while any point inside is uncovered, so a
point in one branch is never checked only in another. Copy-out and later
operands after a cancelled call stay skipped.

Narrow trees (`owned/narrow.rs`, module docs): a maximal subtree of pure
operators whose operands and results are 1 to 64 bits is rendered twice inside
`if (LLG_NV_EXACT(...)) { exact calls } else { llg_nv_put(&slot, one C
expression, width, sign); }`. The test reads the unknown plane of every leaf
(and the range of every run-time select index), so the native expression runs
only for known operands, where it is the exact routine's value; the exact
branch is rendered with the lowering off and reads the temporaries of the
tree's general leaves, so nothing is evaluated or rendered a third time. On
the compact backend only (the legacy one keeps the routines), a tree whose
every operator and leaf has an in-line form (`owned/narrow/xforms.rs`, the
`LLG_NX_*` macros) computes its exact branch from both planes of its leaves
instead: each operator node writes its A and B words into two class scratch
words (`llg_class_words`, at most `WIDE_TREE_MAX_WORDS` a tree, no C local),
the second often from the first, and the root's words go where the native
word goes (a store by words, a condition's `LLG_NX_TRUE`, `llg_nv_put4` into
the temporary). The choice is static per tree, and the routines remain the
definition. Leaves are storage, locals, formals, cells, the visible cells of
net aliases (a port bound to part of a resolved net: `llg_net_alias_read`
clones that cell, which the alias's refresh keeps at the signal's shape) and
the temporaries of cell reads, which every path fills with the target's shape
(`Value::shaped`), and the temporaries of trees both of whose branches put
their shape. A function call, a system function or a container method may be
a tree's first leaf (`narrow::first_leaf`): an operand that both renderings
evaluate before anything else (the root's first operand, through unary and
binary operators and conversions), where the tree stands for an expression
evaluated in place (a value, a condition, a consumer's operand; not a store
that finds its target first), so every effect and read keeps its order. Its
temporary is `shaped` when every path of the routine puts the type's shape: a
system function's or container query's integer put in place
(`Frame::word_value`), `$urandom` and `$urandom_range`, and a packed result of
a subprogram rendered here (its return variable or its depth guard's X or 0;
not an import or a dispatched override), which for a two-state type also
holds no X or Z, so the tree reads no unknown plane of it. A leaf that is
another tree's temporary its exact routines filled
(whose shape is theirs), an indexed select of a wide base, a wide comparison or
reduction, a power or a streaming cast keeps the routines for the tree. Most
forms read an operand's may-be-one and known-one words, shorter for an
operand the emitter knows holds no Z (a literal, a two-state leaf, an
operator's result, or made of those by selects, shifts, joins and
conversions). Both branches fill the same temporary: a tree adds no slot. A condition
(`Frame::condition`) assigns its C `int` in both branches instead: the
native one tests the value word and builds no value. An assignment to a
whole packed target and a local's initializer pass the target's shape
(`narrow_assigned`): the cast by the source's sign and the two-state
conversion join the native expression (for known operands the latter is
nothing), the exact branch converts as a store does, and the value is marked
so that `convert` adds no second conversion. On the compact backend a
two-state conversion of a narrow shaped value outside a tree is the in-line
`LLG_NX_K` of its planes (`Frame::two_state_form`), and a value converted
already (a known constant, a tree whose root converts, a two-state
function result) is not converted again. A condition tests a narrow `shaped`
value, borrowed or a temporary, by its words in place (`Value::truth`). A
short circuit (`&&`, `||`, `->`) whose right operand cannot be a tree leaf (it
has effects and runs only when the left one does not decide the result,
11.4.7) tests its left operand by its words, puts the decided bit in place, and
on the compact backend combines both operands' planes in line when both are
`shaped` (`Frame::logical_form`, the forms of a tree's logical operators), so
its result is `shaped` too; otherwise the routine combines them. Copies of
narrow storage, of a net alias's visible cell and of a sampled image (each
Preponed sample copies the signal's storage) put their words in place
(`Frame::shaped_copy`). Where the store takes a narrow
value by its words (`Frame::words_consumer`: a shadow's or an array cell
shadow's update, a combinational member's store, an unobserved local's
store; `Frame::assign_words` finds a whole target, or a cell from pure
indices, first), each branch calls the store instead
(`narrow_consume_assigned`): the native one by words with the native
expression and no unknown bits, the exact one through the store's descriptor
entry with its result (one call, not a second in-line copy of the word
entry), so no temporary holds the value on the native path. A narrow run-time
index is converted the same way (`Frame::dimension_index`: `llg_nv_index_i64`
on the native path, `sv4_to_index_i64` on the exact one). Each branch holds
one call, so the form adds no C local. The expression is made
of `LLG_NV_*` macros that use each operand once (no declaration, no helper
call returning into a C temporary); on the compact backend they hold no call
and no branch either (a conditional selects by masks and names its selector
twice, so a selector that holds a conditional is evaluated as a tree of its
own), and the test is one `LLG_NV_EXACT` per kind of term joined by `||`: the
leaves' plain unknown words ORed, each test that calls (a slice of a wide
leaf's unknown plane, a wide leaf's whole test), then the operators'
definedness. Clang at -O0 gives every value live across a call or a branch
a stack slot of its own at every site, so this keeps an unoptimized frame
independent of the body (`tests/sim_stack_bounds.rs`); for the same reason
the exact path passes a bit select's index as an operand
(`sv4_bit_select_value`) or, when it is a known constant, as its literal
position. `NARROW_TREE_MAX_NODES` and `NARROW_TREE_MAX_PARENS` bound the
expression, and an operand past a bound is evaluated as a tree of its own. A node is native
only when the shape derived with the runtime's rule equals the IR's. Storage,
locals, formals, array cells and pooled constants keep the width and sign of
their type once the model's defaults ran (the static shape, `rt/value/class.h`;
`LLG_CO_DEBUG` checks every read by words and every storage store), so their
leaves test only the unknown plane (`LLG_NV_B`), as do those of temporaries
every path fills with the planned shape. Any other temporary holds whatever
shape its exact routine returned, so a leaf read from one also compares its
width and sign with the planned ones (`LLG_NV_TB`): the native expression
runs only on leaves of exactly the planned shapes. Widths, signs and bounds are plain integers; constant
values, low bits and shift counts are `ULL` literals, which instance sharing
turns into record operands of generated bodies. Add an operator there
together with its macro, its in-line form (or none, in `xforms.rs`) and
cases in `tests/runtime_value_storage/narrow_differential_probe.c` (a form's
on every pair of bit values).

Wide trees (`owned/wide.rs`, module docs) extend the same form to values of
65 to `CLASS_WIDE_MAX_BITS` bits: bitwise, `+`, `-`, constant shifts,
constant part selects, concatenations and conversions are calls of the
`rt/value/words.h` kernels, each writing its result into words of its own of
the scratch `llg_class_words` (`Tree::scratch`, at most
`WIDE_TREE_MAX_WORDS`). Each call is a statement of its own over constants
and loads that the known branch runs before it reads the tree's words
(`Tree::steps`): no value is live across a call, which an unoptimized build
keeps in a stack slot of its own at every site (`tests/sim_stack_bounds.rs`).
A conditional runs only the chosen operand's statements and keeps the chosen
words' address in a scratch word. Leaves are read in place (`LLG_WV_A`), and
the test adds their unknown tests (`LLG_WV_U`, and `LLG_WV_TU` for a
temporary, both without a call: the B plane exists only while a value holds
X or Z). A narrow comparison or reduction of wide operands is a narrow node
over wide trees (`Op::WideCompare`, `Op::WideReduce`) whose kernel writes its
result into a scratch word the narrow expression reads. A whole
store of a wide tree (`wide_assigned`) binds the descriptor
`llg_class_view` to the tree's words on the known branch (`LLG_WV_BIND`, a
borrow; the legacy backend copies into the exact branch's temporary) and to
the exact result on the other, and the store reads it like any value: every
runtime store reads or copies its value before running anything that could
evaluate another tree. Add a kernel together with a case in
`tests/runtime_value_storage/wide_differential_probe.c`.

`Value` carries code, width/sign/fill metadata and an optional owning descriptor slot.
`expression` returns an owner; `operand` may return a synchronous packed borrow
with its original registered address for later ownership materialization.
Emit ordered setup, calls and cleanup, not nested allocating C expressions.
Non-addressable real results are scalar temporaries; addressable real locals use registered stable cells selected by the escape
proof below.
Packed locals have separate lexical cells from expression temporaries.
A frame's temporaries (`_llg_t`) are only ever a destination or operand of
a value operation or a read-only binding (an iterator, a call argument a
later default reads, a mutation's current value, a stream index), never a
write, NBA, drive, wait, clocking or force target, so nothing looks one up by
address. They live in one scope from `llg_value_scope_begin_temporaries`
(no address-index entry, no clocking/change forget at release), or, in a
C-stack frame (frame base and temporaries, below), in a zeroed C array. A
value that must be such a target gets a local cell instead.
No compiler cleanup attributes, statement expressions, VLAs, alloca, C++
destructors or simulation-lifetime temporary arena.

Borrow packed inputs, own every value-returning operation, and destroy consumed
owners immediately. `owned/operands.rs` admits direct packed signal/local and
pooled-constant borrows only at synchronous consumption sites. A binary's earlier
operand is snapshotted when the later subtree can call, mutate, suspend or contains
an unproven kind. Selected assignment targets keep an owned RHS while capturing
selectors; whole signal/reference assignments may borrow through their one
alias-safe publication call. General expression, call arguments, delayed writes,
stream fan-out, sampled reads and callback outputs retain owners. Never destroy,
move or retag a borrow. Read-only private stores materialize an owner before move.
A packed constant formatting argument (`owned/formatting.rs`) is constructed in
its argument-array entry once every other argument has been evaluated, with no
temporary to move and destroy.

Elide packed cast/resize only when width and signedness match and there is no
context fill. Two-state coercion remains explicit. VPI callback results first
normalize to their declared HDL width/sign: registration
may choose a different runtime shape, and the call arguments specify fallbacks.
Reuse an owned operand's descriptor for a fresh result, choosing the later owner
when the earlier operand is borrowed. Install every packed or string result
through `emit_c::destinations` (why and how: its module docs); `move_string` too.
`tests/sim_stack_bounds.rs` guards frame growth. Register a new value-returning
runtime call there together with its `_to` declaration. A scalar a construct
needs only while it renders (a chain's state, a run-time index and its
validity, a select plan, a condition or case match, a real or string
temporary, an array cell's address) is a pooled scalar (`owned/pooled.rs`),
not a declaration of its own, and the formatter arguments of a frame share one
array: every declared local takes a stack slot of its own at -O0, and an
address-taken one at -O3 too. For the same reason such a scalar is computed
by statements, not a conditional operator or `&&` (Clang at -O0 spills each
operand live across the branch per site), and a select plan is built in place
by a `_to` constructor and passed by pointer (`rt/value/ownership.md`). Non-coroutine functions return packed results through a trailing
`sv4_t* _llg_result` and borrow packed inputs as `const sv4_t*`. Wide constant
limbs used by startup code live in file-scope tables, not compound literals.
Runtime arithmetic may reuse same-width payloads; multiply must preserve aliased
inputs until completion. No HDL destination is mutated before scheduler publication.

Each model's `PackedConstants` registry deduplicates canonical packed constructors
by width, signedness and all three planes, including expanded fills. Procedures
borrow its immutable owners or clone when a retained result is required. Initialize
constants before model defaults/initializers and destroy them after runtime queues
and model storage at close. A one-limb literal that is only borrowed (an operand of an exact call, a
selector kept for a store) is a model constant too: on the compact backend a
`static const sv4_t` with the `SV4_LITERAL` initializer, which nothing
constructs or destroys (the legacy development backend builds it at model
start). In the body of a generate iteration or a port link
(`Frame::instance_payloads`) it stays a literal at its use instead: instance
sharing takes it from the instance's record (8 bytes), where a model constant
would cost every sibling a descriptor and a relocated pointer. A known
one-limb constant that needs a temporary (such a payload, or an owned
literal) is stored into it in place (`llg_nv_put`), never by a call.
Periodic wide constants: `PERIODIC_CONSTANT_MIN_BITS` and `periodic_constant`
docs in `constants.rs`. Registration follows deterministic typed emission, never generated
C parsing or corpus-specific rules. Ending a local scope drops its lexical cell
reference; pending NBA/clocking records retain the descriptor until commit/discard.
This protects identity, not shared/COW packed values. Preserve procedure-root
arguments/results across yields. Clone returns before unwinding cells that queued
writes may still reference. Cancellation unwinds registered scopes without
resuming coroutines or depending on C stack unwinding.

Register pooled constant width/sign facts with instance sharing. Generated
instance bodies may load immutable constants from typed record operands, just as
their literals previously varied per site; constant pointer identity does not
constrain the sharing key. Preserve the existing width/sign and non-generated
parameter-payload exclusions.

Freeze output targets/indices before calls. Keep arguments/copy-out temporaries
alive across suspension; do not admit native-real NBA targets without equivalent
retention. Inline numeric calls reserve escaping results in the caller before
private callee storage and rename internal labels. Static callback returns require
the lowering proof of independence from prior calls; a callback writes its private
result cell even when the result variable is a model signal (VPI or a dump). Ordinary
static calls retain persistent return storage. Static output temporaries retain prior values unless
inout initialization supplies a value; automatic ones receive typed defaults.

`UdpEval` references one typed model-level definition. `owned/udp.rs` emits one
immutable table per definition, shared by scalar and array instances (dense index
and row-scan split: its module docs). The dense index is built from the rows at
generation (first match wins, unmatched X); an evaluation reads each input's
bit-0 state with `llg_sv4_state` and makes one `sv4_fill` of the loaded state.
Inputs are read in order; they are borrowed in place only when every input is a
stable expression, and a constant bit or one-bit part-select of a borrowed base
reads that bit directly, so no input owner or copy exists. Wider definitions use
one `sv4_udp_eval` scan. Gate lowering passes plain
scalar input expressions and keeps selected output indices, sensitivity,
strengths and inertial publication. Row count affects only table data, never the
executable gate body.

Module path sets are table data, not per-instance initializers
(`owned/model/initialization/instance_tables.rs`). Storage emits the zeroed
set records and pools: `llg_path_dest_pool`, the writable row pool
`llg_path_row_pool` (one `llg_module_path_t` per path, set-major, so SDF
entries address `&llg_path_row_pool[row]`) and, when limits are used,
`llg_path_limit_pool`. One interned `llg_path_template_<k>_*` row/destination/
style/limit table per distinct set shape (a module's specify block) plus one
`llg_path_templates[]` row carry everything instance-independent, including
the condition evaluator; per set, `llg_path_sets[]` holds `{ set, scope,
template, condition context }` and the instance's source and destination
references fill `llg_path_source_refs` and `llg_path_dest_nets`. The storage
defaults run one `llg_module_paths_layout` loop, which copies template rows
into the pools in set order, before the pulse configuration, startup SDF and
the `llg_module_paths_start` loop. ADV-008 condition evaluators
(`llg_path_set_<n>__conditions`, MonEval-shaped) take the set's
`condition_context`: an evaluator shared by instance sharing reads its
instance record from it, an unshared one gets NULL.
`llg_module_paths_configure` is emitted only when `IrModel::path_pulse`
differs from its default. Models without paths are unchanged.
Switch networks emit two constant tables after the net groups
(`llg_switch_nodes`: net pointer and bit; `llg_switches`: node pair and
flags), an optional direct-control table (`llg_switch_controls`: control
storage, bit, switch, invert) and one `llg_switches_start` (then
`llg_switch_controls_start`) after the net delays start; a `SwitchControl`
statement is one `llg_switch_control` call. Models without
switches emit neither, so their `model.c` is unchanged.
Timing check sets follow the same template scheme: storage emits the set
records and the terminal, check and line pools (`llg_timing_check_pool` rows
are writable for annotation and addressed by SDF as
`&llg_timing_check_pool[first + check]`) and `llg_timing_set_<n>__pairs` for
combined checks a negative annotation re-solves; `llg_timing_template_<k>_*`
terminal/check/line tables and `llg_timing_templates[]` rows hold each set
shape once, `llg_timing_values` (terminals, then notifiers) and
`llg_timing_line_nets` hold the instance references, and one
`llg_timing_checks_layout` loop runs before `llg_timing_checks_configure(0)`
(when reports are off), the doorbell and the `llg_timing_checks_start` loop.
Rows carry `condition2`, `flags`, notifier indices and the set its `.lines`
(delayed signals: source/target terminal, net and driver slot or none,
rise/fall). `TimingCheckStep` emits `llg_timing_checks_run();`. Models
without timing checks are unchanged byte for byte.
SDF annotations (`model/storage.rs` `render_sdf_annotations`) emit, only
when the model has any: the writable gate delay array
`llg_sdf_gate_delays` (annotated gates read their triple from it),
`llg_sdf_load_<n>` interconnect entry tables, and one
`llg_sdf_annotation_<n>` per annotation (a `llg_sdf_op_t` array with
designated `.kind/.flags/.delay/.reject/.error/.derive/.first` and target
fields, and the value array). `IrStmt::SdfAnnotate` emits
`llg_sdf_apply(&llg_sdf_annotation_<n>);`; startup annotations emit the same
call in the storage defaults, after the path and timing layouts and before
the first `llg_module_paths_start`.
Only destination groups gain `.propagation_enabled = 1` and per-bit
path-stage records; a model without paths emits exactly what it did
before. A delayed group with separately driven parts emits its part bounds
and one record slot per part; a group that starts X calls
`llg_net_start_unknown` in the storage defaults, after the runtime delay
store when its net delay is runtime-valued. Groups with `driven_runs` (T0-D3)
share deduplicated run tables and call `llg_net_start_driven` after the net
storage loop; the storage teardown calls `llg_net_start_release`. Startup
net fills (`WriteNet`) use `llg_net_write_driven`, which settles only the
bits the value drives. `ModulePathStamp` is one `llg_module_path_stamp` call; the legacy
statement renderer rejects it.

A sequential definition emits one `static inline llg_udp_step_<t>` and each
instance one file-scope state record (`IrModel::udp_states`) holding the
base-3 code of its prior inputs and its state, initialized to all-X inputs
and the initial value; a catalog model also points the instance's VPI put
record at it (`model/vpi.rs`, decision A19-D74). `UdpStep` advances the record from the current input
digits; `UdpState` reads its state with one `sv4_fill`. While the next-state
index `3^(n+1) * (1 + 2e)` (`e` inputs named with a transition) fits
`UDP_SEQUENTIAL_DENSE_MAX_ENTRIES` (2^20 bytes) the step makes one index load
per changed input: slot 0 serves inputs without transitions, and each edge
input has a slot per `old - (old > new)`. The index is built by evaluating
`IrUdpSequential::next_state` for every entry, so the emitted lookup and the
IR rule cannot diverge. Larger definitions keep encoded rows and scan them
in the step (level rows, then edge rows on the changed input). Changed inputs
are taken in the order the gate's dependency wait saw them change
(`llg_wait_changes`, decision S3-D5): each input that reads a signal, whole
or at one constant bit, passes that storage and offset to the step, which
takes the logged changes first and then every other input in port order
(decision S3-D2); Z/X changes are skipped.

ArrayMux uses uniform leaf defaults; StructMux passes one period's leaf layout to
`sv4_record_conditional_merge`.
Evaluate each branch once and preserve its self-determined shape; an enclosing cast
must not resize operands before the merge. Predicates evaluate only reached clauses,
convert packed/real truth to one bit, and allocate nothing for skipped clauses.
Pattern member projections convert two-state fields before comparison or binding;
dispose the raw slice when replacing it with the converted value.
Ambiguous muxes evaluate both arms before merging (real results become zero).
A conditional renders code in proportion to its source. Only one whose
alternatives read and combine values, with conditionals nested at most
`CONDITIONAL_REPEAT_LEVELS` deep (`owned/control.rs`), renders them again in
the ambiguous branch, so its known paths pay the predicate test alone; every
other conditional, with string and handle results always, goes through
`Frame::conditional_chain`: the chain `p0 ? a0 : p1 ? a1 : ... : last` is one
flat `do { } while (0)` block in which each predicate and alternative appears
once, a true predicate leaves the block, and the alternatives of ambiguous
predicates are kept and combined after it; each predicate's state and the
kept flag are pooled scalars. Never render an alternative a
second time outside that bound: nesting then doubles the code per level.
Do not emit detached predicates or bypass eligibility through wrappers.

`owned/repeated_values.rs` owns concatenation append emission (loop thresholds:
its constants' docs); the first operand still seeds
the result outside the loop. Evaluate, append and
destroy each operand inside the loop, preserving changing reads and mutations.
The accumulator's runtime width grows each iteration; its Rust metadata records
the final checked width. Only explicitly admitted numeric kinds whose temporary
slots are released locally qualify. Calls and other kinds with distinct resume
sites or lexical storage remain expanded. Declare loop storage through `Frame`
and emit all braces through `Frame::line` so scope narrowing and C9 reloads hold.

`owned/dense_cells.rs` (purpose: module docs) applies to runs of at least
`LLG_DENSE_CELL_RUN_MIN` cells of one packed fixed array (not real, nor a net
for writes); descriptor storage means sparse, activation or descriptor-flagged
arrays, whose reads peek without materializing cells. Reads: concatenation operands, with nested
concatenations spliced in, that are constant-index whole-cell `ArrayRead`s of
consecutive storage offsets become one `*_image` call (not under sampled
reads). Writes: consecutive `Assign`s in one statement sequence to
consecutive whole cells, with one `nba` flag, whose right sides are one constant
(`*_fill`) or same-width slices of one captured local stepping down by the cell
width, under same-width sign conversions or `ToTwoState` (`*_store`); and a
left-to-right streaming target, as an assignment or call copy-out, whose leaves
are exactly such a run. The runtime writes cells in order through
`llg_ba`/`llg_nba_after` after the same cast and two-state conversion as
`store`, so publication, force and NBA behaviour are per cell as before.
A blocking whole store into a net-array cell that holds a plain group's
value (`IrNetArray::stored`, through any signal of its group) is such a cell
store too, unless the cell's store is local-only. In a combinational
member those cells are outputs: the run registers them as consecutive
outputs at once, the description names the run as one entry
(`llg_comb_describe_runs`) and the store is `llg_comb_store_cells`, which
does `llg_comb_store` cell by cell; a constant fill of them, or a run whose
cells are already outputs, keeps per-element code.
Shorter runs and any other shape keep per-element code.

## Value-scope regions

A lexical block (`Frame::begin_block`) and a call with arguments
(`call_target`) are value-scope regions. A region takes a mark
(`llg_value_scope_mark`) and ends the scopes since it
(`llg_value_scopes_end_since`) only when code emitted directly in it calls
one of the registering entry points of `llg_rt.h` (`regions::REGISTERING_CALLS`);
`Frame::line` sees every such call. The region names its mark when it opens
and declares it, when it closes with owners, at the token it left where it
opened (a C local or, with a resume point in the block, a frame field, as any
declaration). A C-stack frame's mark is a pooled slot (`owned/pooled.rs`)
that the region holds while open and the token assigns, so sibling blocks
share one variable instead of one per block at -O0. A jump out of open regions (disable, break, continue, jump
states, cancellation to an activation's exit) leaves a token too: it becomes
the end of the scopes since the mark of the outermost region it leaves that
has owners, or nothing. `Frame::body` and `Frame::into_coframe` resolve both
before any other pass. A false positive (a name in a comment or literal) keeps
a mark; a registration the scan cannot see does not exist, because generated
code reaches the scope chain only through those entry points.

Retention, path by path. Every owner still registered when a region exits was
registered directly in it or in one of its open descendants, after its mark:
- normal exit: a region without owners has nothing left (each nested region
  ended its own); one with owners ends since its mark, as before;
- a jump: the outermost left region with owners has the oldest mark of all
  left owners, so ending since it ends exactly what ending since the first
  left region's mark ended before;
- `return`, run exits and a callee's cancellation (`goto _llg_return`): the
  frame base mark, unchanged;
- suspension: owners stay on the process chain and marks in frame fields;
  regions without owners keep nothing;
- `$finish`, `$fatal`, kill and `disable fork`: the runtime unwinds the
  process chain before its frames are reclaimed; the DPI guard ends since its
  thunk's own mark;
- calls: a callee ends what it registers on every return; a plain randomize
  feed without a frame mark leaves owners only on a run exit, ended by its
  caller's frame base or the unwind;
- fork: a branch has its own chain; storage it shares lives in an owned frame
  object that the declaring region registers, so that region keeps its mark.

Frame base and temporaries (`Frame::frame_scopes`). A frame takes its base
mark only when code anywhere in it registers an owner or its temporaries need
a heap scope; every end of the frame's scopes (`regions::FRAME_END`, at each
exit) follows that decision when the body is taken. Without owners nothing is
registered on the chain while the frame runs except by callees, which end
theirs on every return (a randomize feed that leaves owners on a run exit is
called with lent temporaries, so its caller keeps a heap scope and its base).
A coroutine frame with scope fields keeps both: its prologue runs once per
body, not per resumption. Temporaries are
- none when the frame uses no slot;
- borrowed in member functions (the runtime's `comb.temps`), randomize feeds
  and outlined runs (the caller's);
- a zeroed C array in a C-stack frame on the compact descriptor without the
  VPI catalog that uses at most `regions::STACK_TEMPORARIES_MAX` slots and
  lends none to a feed: each frame end destroys the array
  (`sv4_destroy_array`, empty cells after a normal path, what a failed-access
  or budget exit left otherwise); plain frames are never abandoned (the DPI
  guard's `longjmp` only abandons foreign code, after the exported function
  returned);
- otherwise the heap scope, as before.
