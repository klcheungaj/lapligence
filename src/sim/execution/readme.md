# Event and executable model

`ExecutionModel` owns typed process operations and is the sole whole-model input
to optimization and C emission. Processes have an entry block, explicit blocks,
effects, and terminators. Wrapper control is explicit; nested branches and loops
remain structured operations with source evaluation order.

Ordinary processes use the design scheduling regions. Program processes start
in Reactive, route zero-delay/NBA work through Re-Inactive/Re-NBA, and retain
natural or `$exit` completion accounting.

| Item | Meaning |
| --- | --- |
| `ExecutionBlock.operations` | Ordered typed operations, including structured branches and loops. |
| `Complete` | End the process and release its coroutine. |
| `Jump` | Enter another block without advancing time. |
| `Suspend(Signals)` | Atomically wait on unique signal addresses, then enter the named resume block. |
| `Suspend(BodyControlled)` | Enter the resume block after a waiting operation yields and returns. |
| `ImmediateStore` | Blocking variable/net-contribution update. |
| `EnqueueUpdate(NonblockingAssign)` | Capture a payload for its later NBA commit. |
| `Suspend` | The operation or a transitively called subroutine can yield. |
| `Terminate` | The operation or a transitively called subroutine can end the current process. |
| `Trigger` | Wake registered named-event waiters. |
| `Spawn` | Create dynamic fork-process ancestry. |
| `RuntimeService` | Observable services such as display, waveform control, or termination. |

Optimizers update every execution-owned block, recompute effects, and validate
summaries. Resume and entry blocks may differ; bodies are never reconstructed
from the emptied staging table.

`execution/effects.rs` holds the effect summaries of the subprograms
(`EffectSummaries`): each body is walked once, without entering callees, and the
results are propagated over the call graph. Analysis, validation and emission
read a callee's effects there (`ExecutionAnalysis::effects`, `RCtx::effects`)
and never walk a callee's body; only a static initializer, which follows virtual
dispatch exactly, does. Lowering, refresh and arena reanalysis derive the process
effects and the analysis and then check the operations; `ExecutionModel::validate`
also recomputes both and compares them.

`execution/combinational.rs` ranks the combinational members
(`ExecutionModel::combinational`, decision T1-D15): the processes whose every
turn is one evaluation that only stores (a zero-delay continuous assignment,
port link or gate; `always_comb`, `always_latch` and `always @* statement`).
It is computed once, from the lowered processes, before optimization, which
changes neither wake behaviour nor process indices, so both optimizer modes
use the same members and ranks. The member rule is the comment of `is_member`:
store effects only (`collect_effects` in the mode where a call of an automatic
function without a receiver counts as its body, `CallVisits::stateless_calls`),
no sequential UDP step, no store into a net with a delay stage or a module
path, an Active-region process that is no program or checker process. The
graph has no data of its own: a member's uses are its sensitivity list (the
`TriggerPlan::Signals` of its block, or the leading `WaitAny` of `always @*`,
behind nothing but statement coverage hits, which only count),
its definitions are `IrProcess::writes` and, for a continuous driver,
`ir::continuous_writes` over its body; writers and readers meet in one node
per storage, compared whole. A rank is a level of that graph: 1 for a member
that reads nothing a member writes, else one more than the highest rank among
the members that write what it reads; the members of a loop (a strongly
connected component) take consecutive ranks in process order, below what
reads the loop. Members with no path between them can share a rank, and the
runtime runs those in the order they were woken, so only a dependency
reorders evaluations. The ranks only order evaluation:
the runtime wakes members from their real subscriptions and always takes the
lowest pending rank, so a false or missing edge costs a repeated evaluation,
never a result.

`execution/fusion.rs` groups members (`MemberFusion`, decision T1-D17,
emitted by `emit_c/model.rs`). Copies, continuous assignments of a storage
select that only their own instance reads, are no members: lowering
forwards them before this model is built (`codegen/lowering/copy_forward.rs`,
T1-D20), so their readers read the source. An intermediate is a member whose one output,
written by it alone, is read only by members of its module instance
(`IrProcess::instance`; a port link belongs to none) and by nothing else the
storage walk sees (no other process, sensitivity, assertion, function,
coverage, force or runtime read; a net-array cell storing a plain group's
value is never one, since readers also reach it through its array, which the
walk does not attribute to the cell), in a model without the VPI catalog and
without waveform support; it is one blocking assignment of its whole output
from an expression that only computes a value, outside every loop of the
logic and spawned at startup. Members are taken highest rank first, so an
intermediate's readers are placed before it: it joins their group when they
all belong to one that holds fewer than `LLG_FUSE_GROUP_MEMBERS` members and
read its output whole; any other member of that shape roots a group of its
own. A root's fused evaluation computes its intermediates lowest rank first,
each read once in place at the read and each read more often into a
`DeclLocal`, then the root's assignment with those values in place of the
outputs. The model registers each absorbed member's row with its root's
(`llg_comb_fuse`); the runtime evaluates every member alone through the
time-0 hold, then points the fanout entries of absorbed members at their
roots and sets `llg_comb_fused`, which switches the root's function from its
own body to the fused one. An intermediate's output then keeps its last
value, and a root evaluated where an intermediate's value would not have
changed stores what it holds.

Sibling roots (`execution/fusion/siblings.rs`, decision T1-D19) share one
group: the iterations of one statement of a generate loop inside one module
instance (same instance and source origin, not a port link) that store
constant parts of one storage, or each a whole storage of its own, and read
the same sources. A source is a storage, or the outputs of one class (a
statement key with its sources) as one, so the iterations of a chain of
generate statements stay siblings level by level; iterations reading
storage of their own (a register per iteration) keep their own wakes. A set
whose members read what it stores is no set. Roots join the group of their
set's earlier root, and an intermediate with siblings whose readers span
several groups merges them, while their roots have one rank, the union
holds at most `LLG_SIBLING_GROUP_MEMBERS` members and none of its members
reads what a root of another stores (an intermediate reading what a root of
its group stores stays out). The root of a group with several is its first root of
the highest rank; its fused evaluation computes the intermediates (one that
is a select of a storage stands at each read), then every root's assignment
lowest rank first, and stores each run of contiguous constant parts of one
storage (the drivers of a plain net share its storage) once, at most
`LLG_SIBLING_STORE_BITS` bits wide (`siblings::coalesce`).

`execution/domains.rs` marks the members of clock domains
(`ExecutionModel::domains`, decision T1-D16), computed with the ranks and for
the same reasons once before optimization. A member is an `always @(e) s`
procedure (`IrProcess::armed`, the processes T0-D2 starts first) of the Active
region whose loop body begins with an edge or change list over signals (after
statement coverage hits only), not refreshed and not gated at the write, and
whose remaining statements pass a whitelist: control flow, assignments
(one root each), prints, non-fatal severity tasks, immediate assertions and
calls of functions that keep nothing between calls, each with store and
nonblocking-update effects only. Every storage the member stores into with a
blocking store must be a variable that no other process reads or writes and
nothing outside a process body reads (the storage walk
`opt::walk_storage_references`, which tells the target of a nonblocking
assignment from a blocking store), and every storage of its
`IrProcess::writes` one its own body stores into, so no callee stores for it.
A model with the VPI object catalog has no members. The runtime groups the
members by the list they arm (`rt/scheduler/domains.c`), so a domain spans
instances and modules, and another storage, edge or list order is another
domain; the order argument is in the decision. An uncollapsed input port
that follows its source in step is no other storage:
`execution/domains/copies.rs` points the members' lists at the first port of
the source, by classes of port links that compute the same value from one
source (or from the ports of one class) at one rank outside every loop and
are the only writers of ports that start at their default (the argument is
in its module docs). Members
and combinational members are disjoint by their wait (`WaitEvents` over
signals here, `WaitAny` or a signal suspension there), so a pass that merges
combinational processes leaves membership alone as long as the storage walk
still reports their reads.

`execution/domain_skip.rs` finds the members whose idle turns the runtime
may skip (`ExecutionModel::mark_skippable_members`, run by `opt::run` after
the last effect refresh when `OptConfig::skip_idle` is on;
`ClockDomains::skip_reads`), on the operations the model runs: a statement
and called functions that read only signals, fixed array cells, locals and
constants and do nothing a skipped turn would drop, storage whose every
writer is an assignment the storage walk reports or net alias views (their
visible cells, which every write of their nets refreshes), and targets no other
process assigns (the cells of an array every assignment of which selects a
constant cell are separate targets); the rule is the module docs. The read
set it names is what those bodies read (whole, or over the bit ranges of
lowering's read walk, `IrProcess::member_reads`, a hint only, where they read
a signal only through constant selects; a net alias view at its visible
cell, `IrModel::dependency_name`; an array through its contents marker
when that costs no running store, at the cells it reads when it reads only
constant cells of a dense array, else cell by cell when it is small; nothing
that no writer stores into) and what the statement assigns. It changes no IR;
`codegen/lowering/array_markers.rs` keeps the contents markers the sets
name, the emitter names the set at the member's join and the runtime does
the rest (`rt/scheduler/readme.md`, Clock domains).

`execution/member_dependencies.rs` drops from the dependency lists of
combinational members that evaluate first (continuous drivers,
`always_comb`, `always_latch`) the signals and arrays their optimized
evaluation no longer reads, such as the operands of a branch that a
constant condition never takes (`ExecutionModel::prune_member_dependencies`,
run by `opt::run` after the last effect refresh, from the trigger and the
lowered shape alike): only for a pure evaluation that carries nothing from
one evaluation to the next, for which such a wake would store the values
its outputs hold (decision T1-D15; the rule is the module docs). An
`always @*` procedure keeps its list, as its first evaluation follows a
change of any dependency.

`execution/member_functions.rs` finds the plain functions only members run
(`ExecutionModel::member_functions`), again after each effect refresh: a
function that is no task, method, dispatch target, interface method or DPI
subroutine, and that no other body reaches, a process that is no member, a
helper, a function that is not plain or a model table with expressions (the
tables `opt::walk_model_exprs_mut` walks). One walk enters each body once. A
member's body runs only in the Active region, so such a function does too, and
the emitter stores the unobserved locals of both in line
(`emit_c::owned::Frame::active_locals`).

`execution/analysis.rs` derives the stackless coroutine set and suspendable call
graph after each effect refresh. Processes and fork branches are depth-zero
anchors. Static call-site depth uses the maximum incoming path; sites deeper
than `poll_depth_max` (default 3) anchor and restart the callee at depth zero.
Suspendable recursion is supported: calls within one strongly connected
component use `LLG_CO_CALL_ARENA`, reset depth, and never embed another SCC
member's frame. Depth and deterministic emission orders run over the SCC
condensation DAG; functions within an SCC use ascending function-index order,
and only their descriptors require forward declarations. Phase 3 can force all
incoming static calls to selected oversized callees onto the arena, which
reruns depth analysis with those edges as anchors. The analysis numbers each
function's suspension sites dense `1..N` in emission order. Keys combine the
owning process/function (or fork branch) with a structural operation path, so
optimizer and hash iteration order cannot affect site identity. Inline-expanded
task statements remain in their host and therefore consume the host's resume
numbers; existing inline-recursion rejection remains unchanged.

A context DPI-C imported task inherits the effects of every exported body,
so it suspends when an exported task can consume time (ADV-018). It has no
body; analysis gives it one arena call site (`Call { callee: None }`), the
exported task frame its foreign code requests.

`execution/recursion.rs` finds recursion among synchronous (non-suspending)
subprograms so that SystemVerilog recursion depth never consumes native stack.
Its graph has one node per non-inline subprogram with a body that is not
suspendable; edges come from `EffectSummaries::call_targets` (statement, expression,
string/chandle, fixed-value and inline-constructor calls, without following
callee bodies). A class virtual call contributes an edge to every method with
the slot (`ir::VirtualDispatch`, indexed once per analysis and read by emission), a virtual-interface call to every instance implementation. Every
member of a cyclic SCC is also emitted as a coroutine; a call from a member to
any implementation in its own SCC is an arena call (`is_recursive_call`), and
the slots/methods of such dynamic calls get arena-dispatch helpers. Calls into
an SCC from outside keep the plain C entry, which runs the coroutine on a
synchronous `llg_co_sync` driver, so native stack grows by one driver per SCC on
a call path, bounded by the acyclic condensation. Re-entry through foreign DPI
code is invisible to the graph and keeps native recursion.

Source-backed suspension operations carry a scope-free `IrStmt::Located`
wrapper. Analysis copies that owned origin into each numbered site after every
optimization or arena reanalysis; inline expansions retain the callee statement's
origin. Site metadata uses the individual HDL location, including the owned DB's
physical include/macro expansion mapping. Operations without provenance and
implicit process-trigger terminators fall back to the procedure origin. Shared
instance bodies keep independent descriptors and site tables.

`ExecutionModel::validate` checks reachable targets, typed references, unique
signal triggers backed by emitted packed storage (including bounded constant
array elements), block-local labels, body-controlled wait ownership, resume
regions, packed capacity, effect summaries, and the coroutine side table.
Emission follows terminators using reserved C
labels and independent declaration scopes. Stack sizing covers every block.

Structured waits remain inside operations, not separate blocks. Block-local
temporaries cannot escape; cross-block live locals require checked frame storage,
not jumps past C initializers.

Process origins survive transfer from semantic capture through staging to
execution. Structurally created processes retain the origin of their assignment,
primitive, port, or procedural statement rather than generated C names.
