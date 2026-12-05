# Typed executable operations

The IR represents typed storage, expressions, lvalues, and operations. Frontend
meaning and synthesis classification belong to `sim::semantic`; scheduling
ownership belongs to `sim::execution`. Constructors/accessors enforce local
invariants; `IrModel::validate` and detached-node validation check references,
widths, constants, shapes, and registrations before backend indexing. Recursive
validation covers each variant and its cross-table constraints.

`UdpEval` keeps combinational primitive rows in shared `udp_tables`, with typed
0/1/X input masks and output symbols. Validation checks definition references,
row arity, scalar inputs and the unsigned one-bit result. Optimizer and execution
walkers retain every input; row evaluation stays out of expression trees.

`timing.rs` holds module paths: `IrModel::module_paths` sets of
destination net groups with storage-bit terminal ranges, full/parallel
connection, polarity metadata and twelve-transition delays in scheduler ticks
(`expand_path_delays` applies Tables 30-2 and 30-3). Validation checks packed
sources, unique existing destination groups, ranges within storage and equal
parallel widths; `ModulePathStamp` names a set. The storage audit reads every
source. ADV-008 adds per-path `IrPathEdge`, `IrPathCondition` (index into the
set's `conditions` expressions, or `IfNone`), an `ifnone` group and optional
`IrPathLimits` (reject/error ticks per transition), per-bit destination style
flags and the model-wide `IrPathPulseOptions`; validation checks condition
indices, groups, limit order, style width, percentages and the condition
expressions, which the optimizer traversals and storage audit also walk.
It also holds the ADV-009 timing checks: `IrModel::timing_checks` sets of
storage-bit terminals, `IrTimingCheck` rows (kind, reference and data
`IrTimingEvent` with terminal, transition mask and optional
`IrTimingCondition`, limits in ticks, notifier index, source origin and report
text), condition expressions and a notifier count, plus the model-wide
`IrTimingCheckOptions` (checks, notifiers, messages, negative). ADV-010
adds `$timeskew`/`$fullskew` kinds with `flags`, a second event condition
(`condition2`, the `$setuphold`/`$recrem` timestamp or timecheck
condition), `IrTimingLine` delayed signals per set (source and target
terminals, net-slot or variable storage, rise/fall ticks) and the hidden
`IrModel::timing_doorbell` variable; the unit statement `TimingCheckStep`
runs every marked set. Validation checks terminal
ranges, event terminals, edge bits, condition and notifier indices, edges on
`$period`/`$width`/`$nochange` references and the derived data event of
single-signal checks; traversals and the storage audit walk the conditions and
read every terminal.

`coverage.rs` holds functional coverage (SIM-044, SIM-045): `covergroups` and
`coverage_types` are static coverpoint bin tables (validated for width, key
order and segment shape; `IrCoverWide` keys a coverpoint of 65 to 128
bits), transition automata (`IrCoverTransitions`) and
crosses (`IrCoverCross`, select expressions as boxes of bin ranks);
`IrCoverageType::merge` selects merged type coverage; `IrStmt::Coverage` creates, configures, samples and
controls one instance's runtime record, `SampleRegistered` calls a covergroup's
`sample` method for every registered instance, `Watch` starts the
per-instance event waiter (a captured helper of the sample method) and
`SampleInstance` samples one instance from it; with `strobe` both sampling
statements request a Postponed sample instead (`IrCovergroup::strobe`); and `IrObjectQuery::Coverage`
returns a real percentage. Sample expressions are ordinary IR operands, so the
optimizer and storage audit see every coverpoint read.

`IrStmt::Severity` carries an `IrSeverityOrigin`: `Task` for a design's
`$info`/`$warning`/`$error`/`$fatal`, `RuntimeFailure` (error or fatal; marks
the run failed) and `RuntimeWarning` (warning only) for reports the simulator
generates. The emitters pass an empty `%m` scope for the last two, so the
runtime reports them under a simulator id (SIM-009, SIM-023) instead of a task
id; their site still frames the scope ([messages](../../../docs/messages.md)).

## Ownership and source organization

`ExecutionModel::lower` moves staging process bodies into executable blocks.
Staging entries retain names, helpers, spawn/process/program identities, and
write dependencies because functions, storage, and calls share their checked
tables. Concurrent assertions remain in `IrModel::assertions`, with validated
clock/disable sources, sampled predicates, overlap modes, labels, and Reactive
action identities rather than ordinary procedural blocks. An assertion with
global clocking future sampled value functions carries `IrAssertionFuture`;
its `IrSampledFunc::Captured` operands and future status calls number capture
slots below its slot count, and the validator admits them only there.
`IrModel::free_variables` lists the active free checker variables that
sampled contexts read with current values, and each `IrFreeSet` names a
capture-free solve callback and the assume identities of one checker
instance (17.7.2).

Large designs hold many statement vectors and expression trees at once, and
every slot is sized by its enum's largest variant. Rare or optional payloads
(system functions, lvalue selectors, container/object/call statements and
optional expressions) are boxed; `ir_records_stay_compact` bounds `IrExpr`,
`IrLhs` and `IrStmt`.

`ir.rs` owns `IrModel` and re-exports expression, lvalue, call, statement, event,
assertion, process, function, initialization, storage, and VPI domains. Containers
and objects remain separate. `validate.rs` supplies the shared context for
`validate/` domain checks. A check of a container reference looks the container
up with `CheckedModel::container`, which knows the class of `this` and so
refuses a property container without a receiver outside the methods of its
class. See the [source map](../../../docs/source_layout.md).

## Storage, views, and delayed work

Storage aliases (`IrSignal::alias`: `ref` ports and collapsed port sinks)
identify canonical storage, a variable or a whole resolved net's cell, never
another alias or a true-net alias. True-net aliases retain bit-level
resolved-group bindings through pruning, including read dependencies,
force/release descriptors, and waveform observations. Net-array cells retain
checked bounds and electrical target widths.

Fixed formals carry recursive shapes and exact-width payloads. Union sizes use
the largest member; structs/arrays follow declaration order. Defaults preserve
unpacked leaf state domains and explicit member initializers. `StructMux`
retains the leaf boundaries (an `IrLeafMerge` start mask) and the
default-uninitialized constant of one period of a flattened payload; validation
requires a known start mask with bit 0 set and a period that divides the
payload, without changing packed mux or `ArrayMux` semantics.

Reference bit writes carry typed indices through validation, traversal,
optimization, and stack sizing. Unpacked member/element references can forward
selected views; frontend-illegal packed bit/part reference actuals remain rejected.

`IrInitialization` retains declaration identity, lifetime, origin, execution
phase, and checked persistent targets for static scalar/fixed composites.
`IrInitStep::Execute` carries a static declaration initializer whose typed
transport is a statement (descriptor-backed fixed arrays); it runs in the
before-process initialization frame, must not suspend, and is validated,
traversed and counted as storage reads/writes like process statements.
Automatic initialization stays activation-local; static locals are not lazily
initialized on first call.

Event evaluators, contexts, read dependencies, delayed NBAs, deferred assertion
actions, and real math functions are validated before optimization/emission.
Contexts/actions use activation-owned storage identities, not transient C
addresses. Deferred updates remain distinct from suspension. Procedural delays
hold constant ticks or typed expressions with unit/precision scales, traversed
by validation, effects, optimization, and stack sizing. Cancelable inertial
updates capture packed values and require persistent whole-driver storage.

## Frozen fixed-value, view and projection contract (RTL-099)

The fixed RTL gate freezes these IR shapes; the SIM wave extends them only
additively (new variants, new fields with defaults), never by changing the
meaning of an existing variant:

- Fixed storage: `IrArray` dense cells or descriptor storage (`sparse()`, above
  the 4,096-cell dense threshold), `IrArray::element_uninitialized` defaults,
  and `IrNetArray`/`IrNetCellRun` constant runs for undriven net-array cells.
- Values above packed capacity: `IrFixedValue` (`Array(IrMemoryView)`, `Call`,
  `Conditional` with record-cell `cell_leaves`, `Stream`, `Convert`, and the additive
  stream/pattern operands of RTL-103: `Dense` views of dense integral storage,
  `Packed` values split into cells, `Selected` runtime `with` selections of
  one-dimensional descriptor arrays; the last two may be runtime-sized and
  count as zero bits for static checks), assigned by
  `IrStmt::FixedValueAssign` and compared by `IrExprKind::FixedValueCompare`;
  whole arrays also use `FixedArrayCopy`, `FixedArrayDeclare`,
  `FixedArrayFill`, `FixedArrayOrder` and `FixedArrayReduce`.
- Calls: `IrCallArg::FixedArray`/`FixedValue` and `IrFormal::fixed_array`; a
  descriptor return is a trailing output formal; `ref` passes the view.
- Projections: `IrElemSel::PackedChain` steps and checked selected reference
  views keep every intermediate boundary; writer analysis uses
  `PackedRange`-over-`ArrayContents` cell intervals that never reach the IR.

The matching runtime entry points are the `llg_fixed_array_*` functions in
`rt/llg_rt.h`; value payloads stay behind the `sv4_*` facade. Native, real,
string and resizable payloads are not part of this contract: they keep their
own container/object descriptors and must not be routed through
`IrFixedValue` by widening its element domain.

RTL-101 extends the contract additively with `IrArray::descriptor` (default
`false`): it forces descriptor storage regardless of extent. Column-layout
records and tagged unions (wider than the packed limit, or with a member array
above the dense threshold) store each member array and scalar leaf as such an
array, a scalar leaf as one cell, and a tagged union's tag as one more cell.
Every whole-value operation lowers to the existing per-column shapes
(`FixedValueAssign`, `FixedValueCompare`, `IrCallArg::FixedValue` and trailing
output formals); no IR variant changes meaning. A member array of a record with
no packed form is a column too, with one leaf per cell naming the same
`IrArray`; `real` cells move through `IrContainerStmt::RealColumnAssign` and
compare through `FixedArrayCompare`, whose arrays are sparse or both real. Remaining limits are in
[known issues](../../../docs/known_issues.md#remaining-non-flattened-fixed-value-contexts).

RTL-101b adds one expression variant, `IrExprKind::Sequence`
(`IrSequenceExpr { statements, value }`): run non-suspending setup statements,
then yield `value`. Validation admits only lexical declarations
(`FixedArrayDeclare`, `NativeValueDeclare`), blocking copies (`FixedValueAssign`,
`FixedArrayFill`, `Assign`, `NativeValueCopy`, string/chandle assignments,
`EventAssign`), function calls and blocks of these. Lexical storage declared there belongs to the
expression's value scope and is released with it. Lowering uses it for a call
returning a column-layout record inside an expression (the call fills a lexical
temporary whose columns the comparison or selection reads) and for a whole-value
pattern binding (the copy into the binding's storage, which the enclosing
statement declares), and for an expression-form mailbox `try_get`/`try_put`
with an aggregate or selected operand in a loop condition or step or in a
short-circuited operand (SIM-017: the retrieval and its copy-out run at every
evaluation and never in a skipped one). Effect analysis, storage marking and the optimizer
traversal visit its statements; the owned emitter rejects it in read-only
evaluator callbacks. A subroutine record value with real, string or chandle
members keeps them in one SIM-003 native value (a structure of those leaves
with the record type's nominal identity), passed as one more trailing formal
after the record's columns; no `IrFixedValue` carries a native payload.

`IrStmt::Memory` and `IrMemoryAccess` carry `text: Option<Vec<u8>>`: for
`$sreadmemb/$sreadmemh` (ADV-026) the words of the load, with `path` only the
label of its diagnostics; the validator rejects text on a dump, and the legacy
fragment emitter rejects a load with text (the owned emitter brackets the
runtime call with `llg_memory_text_begin`/`llg_memory_text_end`).

SIM-027 adds one statement variant, `IrStmt::MemoryAccess`
(`IrMemoryAccess`), for `$readmem*`/`$writemem*` on memories without model
array storage. `IrMemoryStorage::Image` addresses the memory's packed image
(cell 0 in the most significant bits) through its root, evaluated once: a
load carries the root as an lvalue (`IrMemoryImage::Target`, which the task
writes; optimizer and effect walks treat it as read and written), a dump as a
value. The emitter loads a stable packed cell in place and copies any other
root, storing it back in one blocking store. `IrMemoryStorage::Container`
names a dynamic array, queue, integral-index associative array or a fixed
class property's container, accessed in place; an empty `root_dims` means its
size is read at run time, and a resizable container with empty `root_dims`
and one `sliced` dimension is a slice the runtime checks against the current
size. `IrMemorySelector::kind` marks a selector that positions the view's
slice instead of indexing a higher dimension: a variable `[i +: w]`/`[i -: w]`
position (`SliceBase`, after every index selector, with `dims` holding the
constant-position placeholder of the same extent) or the two runtime bounds
of a queue range slice (`SliceLeft`/`SliceRight`, `$` lowered to the last
index). The emitter resolves them once when the task runs (decisions
S27-D19/D20); other fixed-array views carry only `Index` selectors. A
container whose elements are fixed arrays of packed words takes one element
through a leading `Row` selector (`root_dims` are the element's dimensions and
the remaining selectors view inside it, `IrMemoryAccess::view_selectors`;
S27-D21). An integral-index associative array of packed words has no
geometry: its addresses are keys. When its elements are fixed arrays it takes
the same `Row` selector (the key) for one element (S27-D23..D25). The whole
container of fixed arrays, or a slice of its elements, is not a memory
(S27-D22). A class key (`IrAssocKey::Class`) is an integral key of
`CLASS_KEY_WIDTH` bits holding the object's address: `IrObjectQuery::ClassKey`
makes one from a handle and `IrChandleExpr::ClassFromKey` reads one back.
The view geometry (`origin`, `selectors`, `dims`, `strides`, `total`) is the
one fixed-array memory views use and is validated by the same
`validate_memory_geometry`. Module and static memories keep their existing
fixed-array runtime call.

## Descriptor-backed native values (SIM-003)

Native records live next to, not inside, the fixed-value contract.
`IrModel::native_types` holds bounded `IrContainerElement` record/fixed-array
shapes whose leaves are packed, real, string or chandle
(`native_values::validate_native_type`: depth and per-level item limits,
nonzero nominal ids, no unions, events or classes). A queue, dynamic or
associative member is a null container slot in the descriptor; its storage
is a companion `IrContainer` of each root (`IrNativeValue::companions`, same
lifetime as the root, SIM-007).
`IrModel::native_values` names each storage root: persistent roots carry a
unique C name; activation roots are declared lexically by
`IrStmt::NativeValueDeclare` or bound by an `IrFormal::native_value`, and the
validator rejects uses outside that scope. `NativeValueCopy` copies between
roots of one type. Calls pass `IrCallArg::NativeValue` (a root),
`NativeLeaves` (a fresh root built from leaf expressions, with one source
container per companion) or `NativeCall` (a fresh root filled by a nested
native-result call). A `ref` native formal aliases the caller's root; a
specialization that binds the formal to a module, static or procedural-block
record instead lists it in `IrFunc::bound_native_refs`, its callers pass
`NativeRefBound` (null parameters) and its body never uses that formal's root
(SIM-008). An `ElementRef` operand binds a `ref` formal to a container element or
a member of one through a retained reference, or among a module-like record's
stable leaves by a run-time index. Declarations, copies and every native operand carry the
companions too: a native formal lists them in `IrFormal::native_companions`,
each an extra `void*` C parameter after the value's own, passed with the
container-formal copy-in/copy-out protocol. Leaves are read and
written through `IrNativeAccessKind::ValueItem` accesses with a constant
`item_path` and the existing local/string/chandle statement forms, so effects,
optimization and stack sizing see ordinary named reads and writes.
A native value some wait reads has `IrNativeValue::marker` set (FIN-001 R0):
the emitter then toggles one contents marker after every statement that stores
into the value (leaf accesses, whole-value copies, output actuals, located
nonblocking writes at commit, stores through a `ref` formal bound to it). A
model-lifetime value owns the marker and waits name it as
`IrDependency::NativeValue`; a record class property publishes on its object's
handle marker and waits name it through an `IrNativeAccessKind::ClassRecord`
access. Values without the flag emit nothing.

## Native nonblocking writes and conditionals (SIM-004)

`IrStmt::DelayedStringAssign` and `DelayedChandleAssign` name persistent
string/chandle storage by C name and queue an owned issue-time value; the
untimed `<=` form is the same statement with `IrDelay::Constant(0)`. Module
record NBAs lower to one such statement (or a packed `Assign`/`DelayedAssign`)
per leaf. `IrStringExpr::Conditional` and `IrChandleExpr::Conditional` carry an
integral predicate and two lazily evaluated arms; an ambiguous predicate keeps
equal values and otherwise yields `""` or null. Native record conditionals
lower to a `Case` on the predicate's truth and leaf-wise merges of captured
leaves, or past `CONDITIONAL_EXPANSION_LEVELS` to one sequence with jumps
(`codegen/lowering/expressions/conditional_expansion.rs`), never to
`IrFixedValue`. The jumps are steered by an `IrStmt::JumpState`, a plain C
integer that holds no value of the design; an integer the design can observe
stays a `DeclLocal`. `IrContainerStmt::NbaLocate` and `NbaLocateEnd` bracket one
ordinary NBA to name an item inside a native value (a member of a fixed-array
record element, a static subroutine record leaf): the element position is
fixed at issue and the runtime finds the item again at commit
(`src/sim/rt/values.md`). `ContainerNonblocking` is a whole queue, dynamic or
associative array NBA and owns a copy of its source from issue to commit.
`NbaHoldOpen`, `NbaHoldClose` and `NbaHoldRelease` keep the updates a write
queues under an event or delay control, whatever their form, in a hold of
`IrChandleExpr::NbaHold` until the control releases them.

## Recursive containers and handle storage (SIM-006)

`IrContainer` storage has three homes. A model-global container
(`is_global_storage`) is one static variable with contents and shape
dependencies. An activation container (`activation`) is created by
`IrContainerStmt::Declare` (subroutine and procedural-block automatic locals,
call temporaries) or bound to a container formal (`IrFormal::container`, a
`void*` parameter naming caller-created storage of the same type); it has no
dependencies, so event controls and monitors on it are rejected. A class
property container (`class_field`) lives in each object and is addressed only
through the receiver of the class's own methods. Calls pass
`IrCallArg::Container` (the call copies inputs in and outputs back, so the
callee never aliases the actual) or `ContainerValues` (a packed/real pattern
built at the call); a container result is a trailing output formal.

Element types may be records, fixed arrays and identity handles (events,
processes, class-like objects, chandles). Whole record elements move through
`IrContainerStmt::SetValue`/`GetValue` with `IrValueSlot` (element, push,
insert, pop) and native temporaries, or, from a record of the element's own
type into a dynamic array, leaf by leaf through
`IrContainerStmt::SetElementItems`, which publishes once when a leaf changed;
members are read and written in place
through `IrNativeAccessKind::ElementItem` with a `ContainerElement` receiver
(an `ItemElement` receiver selects an element of a fixed-array item with
run-time indices, below a `ContainerElement` or a `NativeRoot`),
and writes notify readers once the statement completes. Event elements are
reached through `IrEventRef::Handle`; process elements through
`IrProcessExpr::Handle`. A process value written into plain handle storage
is `IrChandleExpr::PinnedProcess`; `IrObjectStmt::ProcessRandom` and
`IrStringExpr::ProcessRandState` reach another process's random stream.
Containers never travel as `IrFixedValue`.

## Fixed-array views, native tagged unions and native bindings (SIM-007)

A fixed array of strings, handles or native records is an `IrContainer` of
kind `Dynamic` with `initial_size` set: storage is created at the declared
size and declared indices are normalized to storage positions at lowering
(`fixed_view_ranges`). A multidimensional one keeps its cells in row-major
order (`fixed_view_dims`): an element select of every dimension is one
storage position (-1 when any index is outside its own dimension, X bits kept)
and a row select is the contiguous run of cells below it, so rows reuse the
slice forms. A row of a multidimensional class property of packed cells
copies to and from other rows and resizable arrays by `CopyRange`, is written
from a fixed-array value or pattern by `IrContainerStmt::SetRange` (values
evaluated first, one range write) and is read into a fixed-array variable cell
by cell. Whole-array `==`/`!=`/`===`/`!==` is
`IrContainerExpr::Equal` (element-wise; sizes must match). Slice reads and
writes are `IrContainerStmt::CopyRange`, ambiguous conditionals
`IrContainerStmt::Merge` (elements merge leaf by leaf: equal leaves survive,
others take their default), and NBAs `IrContainerStmt::Nonblocking`, which
copies the source and evaluates its optional intra-assignment delay at issue
and commits at NBA time of the current or delayed step. The legacy emitter
rejects `CopyRange`, `SetRange`, `Merge` and `Nonblocking`.

A tagged union with string, real, record or class-handle members in a
module/static variable is per-leaf storage: a four-state `$tag` signal plus
each member's own leaves; checked accesses reuse `TaggedSelect` over the tag.
`IrPatternExpr::native_bindings` lists the string, chandle and value captures
a successful match performs after its packed bindings (`IrNativeBinding`).

## Real references, real arrays and real sampling (SIM-005)

Reals stay numeric and never enter the integral fixed-value contract.
`IrCallArg::RefAddr` with width 0 binds a real `ref` formal (`IrFormal::real`
plus `Ref` mode) to one real cell: a real signal, real local/formal storage, a
whole real array element, or a forwarded real reference (`IrLhs::Ref` width
0, writable only through a real ref formal). The C ABI is a `double*`; writes
are ordinary real stores. `IrFormal::real_array` names real fixed-array
storage of a formal or result (an `IrArray` with `real`); automatic storage is
an activation declared by `FixedArrayDeclare` and emitted as a lexical
`double` buffer, never `llg_fixed_array_t`. An activation array a
fork-join_any or fork-join_none branch names is declared by
`FixedArraySharedDeclare` instead: one object of a reference-counted frame
that each detached branch captures (`StorageKind::Array`, `Shared`), so the
array outlives the declaring activation; a fork-join branch borrows it.
Procedural blocks declare real arrays the same way. Its operands are
`IrCallArg::RealArray` (whole storage: copied for inputs/outputs, aliased for
`ref`), `RealArrayValues` (declaration-order element values for an input) and
`RealArrayCall` (a nested real-array result, like `NativeCall`).
`IrStmt::RealArrayOrder` reorders stored real cells numerically.
`$past`, `$stable` and `$changed` over a real (decision AA-D8) keep the
argument's exact 64-bit IEEE image (`IrSysFunc::RealToBits`) in a packed
history domain: `$past` decodes it with `BitsToReal`, and the status functions
compare the images bit for bit like any packed sample; `$sampled` of a real
reads a numeric Preponed snapshot.
The IR carries no registration for the signals a sampled context reads:
the emitter records each signal it renders through the Preponed snapshot
(`SampledReads` in `src/sim/emit_c/context.rs`) and registers exactly those,
value-only, without the per-slot history that clocking input skews read
(`IrInitStep::RegisterSampled` and `RegisterSampledHistory` stay for
clocking sources).

## Bounded packed selection chains

`IrElemSel::PackedChain(Vec<IrPackedSelect>)` stores successive fixed-array-element
slices. Each step has a typed integral physical-LSB base relative to the preceding
value and a positive result width including remaining element stride. Negative,
unknown, or out-of-range bases represent X/no-write behavior, not malformed IR.

Validation rejects empty chains, real selectors/elements, zero widths, and read
results not matching the final unsigned width. Nested expressions participate in
reference checks and capacity accounting. Both expression visitors expose every
step to optimization, dependency discovery, address snapshots, and stack sizing.
Folding cannot merge steps or erase intermediate bounds: clipping is relative to
each selected value, even when the root contains more bits.

## Randcase selection (SIM-031)

`IrSysFunc::Randcase { weights, sum_width, origin }` is a signed 32-bit
expression: the index of the chosen `randcase` item, or -1 when every weight is
zero. Validation requires at least one packed weight, `sum_width` equal to the
widest weight plus `ceil(log2(items))` bits and below the packed-value limit.
The weights are evaluated in order into separate temporaries before the one
runtime call; traversal, reads, effects (`RuntimeService`) and folding visit
every weight. Only the owned emitter renders it; the detached legacy emitter
rejects it. It draws from the calling thread's stream like `$urandom_range`.
`strict: true` (randsequence rule selection, ADV-016) makes a negative or
X/Z weight a run-time error instead of its unsigned bit pattern.
`IrSysFunc::RandJoinPick { lengths, ratio }` is the signed 32-bit index of the
next `rand join` sequence to advance (remaining element counts and the real
ratio), or -1 when all are exhausted; it has the same effect and emitter rules.

## Fixed-array reductions

`fixed_array_reductions.rs` models nonempty folds over immediate unpacked elements.
`Array` sources reference rank-one storage; `Value` sources hold declaration-order
payloads. Maps bind an item and signed 32-bit declared index lexically, preserving
enclosing locals/formals. Nested sources evaluate before inner bindings shadow them.

Validation checks extent, element/result widths, map tags, and iterator shapes.
Capacity includes the materialized index; traversal, reads, effects, and stack
accounting cover payload and map expressions. Optimization may simplify children,
not promote destination widths or discard receiver/map effects. Seeding from the
first element preserves singleton Z values. Folds do not imply resizable storage.

## Sequential predicates and patterns

`IrExprKind::Predicate` is a nonempty ordered sequence producing unsigned one-bit
truth without contextual fill. Each reached clause uses its entire value: real
nonzero or packed reduction-OR. Only definite true advances; false/X returns
zero/X without evaluating later clauses. This is not `LogAnd`. Validation,
capacity, effects, traversal, reads, and stack budgets inspect every potential
clause. The IR carries no pattern bindings or source DB references.

`IrExprKind::Pattern` owns its value, optional constant/binding, recursive
structure/tagged checks, and exact/`casez`/`casex` mode. Tag discriminants always
match exactly; wildcard modes affect payload constants only. Pattern cases
capture one selector `LocalRead` shared by all items, with ordered filters.
