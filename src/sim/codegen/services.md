# Lowering: randomization, coverage, time and native services

## Constrained randomization

`randomization/` lowers `randomize()`, `std::randomize()` and the mode methods
(IEEE 1800-2009 clause 18; scope and decisions S29-D1..D10 and S30-D1..D11 in
[docs/lrm_decisions.md](../../../docs/lrm_decisions.md)). Each problem is one
static `IrRandProblem`. A class `randomize()` without inline constraints
calls, per dynamic class case, the feed function of its class and selection
(`lower_rand_feed`): a void method of that class, lowered once in the class
scope, whose formals are the call's index into `IrModel::rand_sites` and the
status output, which the call binds to its result variable by address. Each
site record keeps the call site's own solver session, problem name and site
string, so caches, warnings, messages and the object's stream are per call
site as if the feed were inline. A call with inline constraints calls, per
dynamic class case, a feed of its own (`inline_randomize_case`): its block is
part of the problem, so the feed is lowered in the caller's lexical context and
names caller storage exactly as the caller's code would (18.7). Its
`IrFunc::caller_frame` lists the caller's automatic storage the block names
(`randomization/caller_frame.rs`): the object's handle cell, then each
packed, real, string or handle local, container, record, activation array,
input formal and `ref`/output formal descriptor, every one a
`StorageOwnership::Borrowed` capture that the call passes by address and the
feed reads in place. A feed never suspends between its call and its return, so
reading by reference is exact, including after `pre_randomize()` writes a
variable the block reads (18.6.2). Static storage and class properties need no
capture. Only `std::randomize` and free checker variables are fed in place,
one problem per site, because the variables they randomize are the caller's own
storage. Constraint expressions are
lowered by the ordinary expression path while `RandLowering` maps every random
variable to a `_llg_randvar_<k>` placeholder (`lower_expr`, `class_field_cell`,
receiver and `this` hooks), and `ProblemBuilder` turns the placeholder-bearing
IR into solver nodes. Subtrees without placeholders become state leaves read
once before the solve; logical operators keep their structure so guards
(18.5.12) can suppress an erroring leaf. Never let a constraint read random
storage directly: `check_direct_reads` is the backstop, and a constraint a
problem cannot express is a located error, never silently dropped.

`rand_mode`/`constraint_mode` state is hidden one-bit two-state storage per
random property and per root constraint block (overriding blocks share the
root's bit; static members use a static signal), invisible to `%p`. A fixed
array of `rand` handles whose element a `rand_mode` call names also keeps
one off bit per element (S30-D16, S30-D17). The
dynamic class is resolved through `DynamicCast` cases, most derived first (a
dispatch over more than `RAND_DISPATCH_CHAIN_MAX` cases, class or unit, is one
flat `case` instead of an `if`/`else if` chain, so C nesting stays within
compiler limits for classes with hundreds of derived classes); the
most-derived user `pre_randomize`/`post_randomize` (declared line != 0) runs
before modes and state are read and after the commit. A value-form randomize
is hoisted into `rand_prelude` where it runs exactly once per statement
evaluation; in a short-circuit or conditional operand or a loop header it stays
in the expression as an `IrExprKind::Sequence`, evaluated in place. Other
contexts (a wait, an event control) reject.
Commit-after-solve (18.6.3): `randomization.rs` module docs.

Arrays, `foreach` and `rand` object members make a problem a template with
units (`templates.rs`, decisions S30-D5..D13): unit 0 is the randomized object
or `std::randomize` scope, each other unit a class an object reached through a
`rand` handle can have, or a handle array (a slot with `llg_cr_link` per
element; non-random properties read through its elements are inactive
variables); variables, arrays and handle slots are problem-wide,
one per property declaration. A slot whose class has derived classes links
its child with the unit the problem's `class_units` table gives the child's
dynamic class (`llg_cr_class_unit`), one link per slot in each unit instead
of a class test per derived class: with a recursive `rand` handle every unit
holds the slot, and the tests made the C cubic in the class count. A call
still builds one problem per class the object can have, each with one unit
per class the handles reach, so a recursive handle stays quadratic. `template_forms` runs before a constraint
expression is lowered and registers array selects, `size()`, reductions
(`item`, `item.index`), `inside` an array, members and null tests through
`rand` handles as `_llg_randvar_t<n>` placeholders that `random_placeholder`
returns; `check_template_uses` rejects a form lowered another way and a random
array read directly. The generated code walks the instances the runtime
registers (`pre_randomize`, variables, blocks, leaves, arrays, links), then
commits arrays and member objects and runs `post_randomize` in registration
order (S30-D7). Problems without these forms keep the flat SIM-029 shape.
A `rand` associative array with an integral index type is an array of kind
`Assoc`: fed entry by entry in key order with its keys (`SetKey`), its loop
indices typed as the key, its selects restricted to keys known at expansion
(S30-D20).
A `solve...before` whose later side is a random array size becomes an order
side `RAND_ORDER_SIZE | array` (S30-D19); `check_presize_orders` rejects the
variables it orders first when a conjunct reads them with elements of an array
of random size.

## Functional coverage

Covergroup lowering and its synthetic class layout: `coverage.rs` module docs.
Only groups that a `new` or an instance method call names lower; the class is
`class_nodes[group]`, field 0 is the record chandle, input fields are
`class_fields[formal]`. While a sample body or an
option lowers, `coverage_scope` makes argument reads go through the
covergroup object and `coverage_ref_actuals` maps each `ref` formal to the
variable bound by that variant; the owner is the method receiver, so owner
properties lower as ordinary class fields. Bins are resolved here (19.5.6 on
the operand of the frontend's conversion to the coverpoint type) into sorted
disjoint key segments; signed keys flip the sign bit. A coverpoint of 65 to
128 bits lowers on 64-bit keys (`coverage/wide.rs`): its items first record
128-bit value ranges, whose classes (exact, one key per value, inside `[]`
and `[N]` items) then give every item, transition range and `intersect`
value its runtime key; `IrCoverWide` carries the classes to the runtime. Transition bins become
compile-time automata in `coverage/transitions.rs`, whose `Tables::consume`
mirrors the runtime `llg_cov_consume`; it also sizes `[]` arrays, counts
coverable sequences and finds `detect_overlap` pairs within fixed budgets
(exceeding one is a located llg-limitation error; the overlap search warns
where it stopped). Transition values that read covergroup arguments keep
their items per step in the tables, and each instance builds its classes
from them; such coverpoints may not need those searches (no `[]` bin
reading an argument, no removal bins, no `detect_overlap`). Cross select expressions
become DNF boxes over value-bin ranks (`cross_select`), at most
`MAX_SELECT_BOXES` per bin. Options are checked at their 19.7 levels
(`check_option`); type options must be constants. A clocking event on static
storage lowers to one sampler process spawned before user processes. An event
reading an argument or owner property becomes a waiter per instance
(`emit_covergroup_waiter`): a `CapturedBranch` helper of the sample method
whose only capture (slot 0) is the covergroup object, lowered with that object
as `coverage_scope` and the owner field as class receiver, and started by
`IrCoverageStmt::Watch` in `new`; `ref`-variant events dispatch on the bind
field. `type_option.strobe` turns the sample into a Postponed request.
Block events are injected into the named subroutine body in
`collection/function_bodies.rs` (a `return` there becomes a store and a jump
to the label before the end samples, `EmitCtx::coverage_end_exit`) and into
named blocks in `statements/dispatch.rs` (the event names the block's label
scope, resolved by `named_block_statement`); `check_coverage_block_events`
rejects any target that never reached either.
Diagnostics must stay located (`coverage_error`), and every coverpoint read
must stay an IR operand so `opt/passes/storage.rs` sees it.

## Time, output and native services

Use the owned units/precision of the nearest module instance, package, `$unit` or
class-declaring scope (`Db::declaration_time_scale`) and typed `IrDelay`; round complete real
delays once locally before checked scaling. Packed X/Z delay becomes zero, negative
packed values convert to unsigned 64-bit time, and finite negative real delays
convert after local rounding (constants take the runtime conversion); reject
nonfinite real delays and tick overflow. `timescale.rs` owns tick representation; keep the runtime timescale-
agnostic. `$time`/`$stime` round to calling units with halves upward; `$realtime`
keeps fractions. `%t` carries physical units through runtime `$timeformat`;
`$printtimescale` reports its instance/`$unit` operand, or the scope containing
the call, in the SV 20.4.1 format. Code-bearing packages and `$unit` join the
design tick. A `$unit` without `timeunit`/`timeprecision` has no recorded scale
(a `timescale directive does not set it, SV 3.14.2.3): it uses unit 1ns and the
finest declared precision capped at 1ns, or 1ps when nothing is declared
(decision F2-D2). Frontend owns inheritance.

Real/shortreal use typed doubles and f32 rounding at shortreal writes; packed/real
conversion rounding: `lowering.rs` module docs (at actual width).
`$rtoi` truncates to signed 32-bit (nonfinite X, finite overflow modulo 2^32);
`$itor` preserves packed width/sign and rounds real input through signed 32-bit.
IEEE bit-reinterpretation inverses require 64/32 bits and zero X/Z. Typed constants
share conversions. Validate all 21 Table 20-4 math functions, evaluate each argument
once and retain libm domain/nonfinite behavior. Do not infer real expressions from
source or bypass context-specific rejection guards.

Parse display formats during lowering (`objects/format_text.rs`, shared by every
display, file, string and severity task); `%d` retains signedness and `$write` omits
newline. Arguments stay typed: never re-parse rendered text. Literal string
arguments start format segments, `%m` comes from `format_scope` (nearest named
block, named fork (its target block), subroutine or generate block; in class
methods the class below the scope from `Db::class_declaring_scope`, S99-D10; an
`extern` body is named once, not also by its prototype, CD-D2), and non-`%p`
conversions of unpacked values
or handles reject. `%p` lowers to `IrStringExpr::Pattern` (`objects/patterns.rs` docs); the
runtime walker's limits are in `rt/scheduler/patterns.c` docs. Monitors/strobes run after settled Active/Inactive/NBA work; the latest `$monitor`
(plus any number of `$fmonitor` lists), registration/enabling forces a report,
time-only arguments do not retrigger. A deferred report in a static subroutine may
name model storage (static formals and locals included, string and handle ones
as model objects); activation-bound storage (`activation_bound_ref`) rejects. A
report in a class method carries its receiver (`MonitorSet::receiver`): the
runtime passes it to the evaluators as their context and keeps it reachable.
`report_read_plan` chooses how a monitor watches each argument. Property paths are
exact (`report_dependencies`): `with_dynamic_reads` names the storage, the handle
markers and the root handle, and the native accesses among them go to an
`IrPreFn::MonitorReads` resolver the runtime runs after each evaluation, so a
rebinding moves the triggers. A member of a native record property is exact
too, through its record's contents marker
(`IrNativeAccessKind::ClassRecord`), and a static subroutine record's through
`IrDependency::NativeValue`. A path no dependency can follow rejects with its
location. A call of a function or nonvirtual method is exact too when
`report_plan` (`collection/dynamic_reads/report_plan.rs`) finds that every class
read of its body binds through the call's handles, without lowering anything;
`report_dependencies` then names that storage through the wait planner's callee
walk, and a read the walk cannot bind after all is a located error. A call
that does not bind (a virtual method, a callee local holding different
handles), a virtual-interface member or `%p` of a class object sets
`IrStmt::MonitorSet::poll`: the runtime then re-evaluates it at every settled slot
(`LLG_MONITOR_READ_POLL`). An
argument that computes only from `$time`, `$stime` or `$realtime` is listed in
`time_args`: it prints but never triggers a report (SV 21.2.3,
`LLG_MONITOR_TIME_ARG`).
Deferred callbacks need owned environments. The `$dump*` tasks dump only when
`CodegenOptions::wave_tasks` or a driver file (`waveform`) asks for it
(S47-D16); otherwise each lowers, after its argument-count check, to
`IrStmt::WaveIgnored` (one run-time `SIM-024` note, arguments not evaluated)
and the model stays without waveform support. Waveform controls preserve source/depth
identity against the fixed catalog; a `$dumpvars` argument naming a variable must
match waveform storage after lowering (S47-D9), and waveform names drop the loop
generate construct level (`tb.g[0]`, S47-D10). Static block and subroutine
variables and events go in `IrModel::wave_variables`, built once at the end of
lowering in waveform models only, so they reach neither the VPI catalog nor
`hdl_name` diagnostics; a dumping `$dumpvars` anywhere gives static functions result
signals so the result can be dumped; omit waveform/libfst when unused, reject
`$dumpports`, warn/skip `$displayon`/`$displayoff`. Packed string literals remain
unsigned MSB-first byte vectors (empty is one zero byte), with normal pad/truncate;
SystemVerilog strings remain separate native owners.

Sampled-value functions intern one `IrSampledClock` per lowered clocking event
and gate and one `IrSampledDomain` per (clock, sample expression), keeping the
deepest `$past` depth, so overlapping calls share history. A single direct
packed-signal edge is an `Edge` clock; any other legal event list is an `Event`
clock ticked by a synthetic `WaitEvents` + `SampledClockTick` process spawned
before other time-zero processes. `iff` and the `$past` gate read current
values. Classify argument types from the Db before lowering: §16.6.1-excluded
types are illegal, unpacked/queue values are explicit unsupported; never coerce
a non-integral value into packed bits (reals use their exact 64-bit image).
A selection of a static fixed-array cell is sampled with its index: after
lowering, `mark_sampled_cell_arrays` gives each dense array that a history
domain, an assertion expression or a `$sampled` argument selects a Preponed
cell image (`IrArray::sampled_image`); descriptor arrays keep their own saved
cells. Container elements stay explicit unsupported.

Concurrent assertions use dedicated instances, immutable sampled predicates,
explicit clocks/disable/control metadata, per-attempt/thread locals and ordered
match-item effects. Preserve Slang actual/default expansion. Clock flow and leading-clock registration: `assertions/clocks.rs` module docs
(parentheses come from `Db::is_parenthesized_assertion`). A clock on one
direct packed-signal edge stays an edge clock; every other clocking event
(event lists, `edge`, value changes, bit selects, clocking-block events, `iff`
gates off the leading position, `$global_clock`) is a planned pulse clock: a
hidden one-bit signal pulsed at most once per time step by a synthetic
process (`IrStmt::AssertionClockPulse`, `llg_assertion_clock_pulse`), shared
by equal event lists. `$inferred_clock`/`$inferred_disable` defaults resolve
at the instance (16.15.7). Locals are initialized at attempt entry when their instance starts the attempt
(formals first, then Db `assertion_local_initializer`s in declaration order);
the inlined fallback: `assertions/locals.rs` module docs (copy-out is a
transition of its own). Property-level locals are forced into the antecedent graph and
inherited by the consequent (`PropertyLocalInit`); property-engine operands
reject them. Subroutine match items: `assertions/match_calls.rs` module docs
(`IrExprKind::MatchCall`, `DeferredAssertion` pre-fn). Sequence end points:
`assertions/endpoints.rs` module docs. An assertion that calls a global
clocking future sampled value function (16.9.4) is completed by
`finish_future_assertion` (`assertions/future.rs` module docs) at every
registration site: its sampled subexpressions become captured operands and it
carries `IrAssertionFuture` (the global sampled clock and slot count);
`expect`, end points and asynchronous aborts are located rejections.
Sequence composition chooses its mechanism per site: one-cycle operands of
`and`/`intersect`/`throughout`/`within` stay one sampled `&&` atom; multi-cycle
operands become an `IrSequenceJoin`. Repeated non-Boolean sequences re-lower
their body per literal copy (an unbounded bound loops the last copy), within
`SEQUENCE_STATE_BUDGET`; never introduce a fixed unroll depth for `$`.
Assignments to locals inside join operands and differently clocked join
operands stay explicit rejections (16.14.1 makes cross-clock ones illegal). A
property that the predicate/sequence forms cannot represent
(`property_requires_engine`) lowers whole to an `IrProperty` node table
(`assertions/property.rs`): every node and sequence carries its own clock from
the program's clock list (leading clock first), single-tick operands are
sampled atoms on their clock, and the `strong`/`weak` default comes from the
assertion kind. The emitter also renders the condition of each asynchronous
`accept_on`/`reject_on` as a current-value atom after the sampled ones (its
ABORT node's `third`), which the runtime checks between ticks (S38-D13). A recursive re-entry (16.13.17), which Slang leaves
unexpanded, becomes `IrPropertyNode::Call` of the nearest enclosing expansion
of the same property whose actuals have equal structural keys and whose
flowing clock is the same (Annex F.7); the call site's actuals are read from
any expansion of the same site. An instance with local variable formals or
declaration assignments becomes `(1'b1, local = init ...) |-> body` on the
body's semantic leading clock, one initializer per leading-clock operand of
`and`/`or`/`not` (16.14.7, A13-D8); its re-entry with equal non-local actuals
binds the call site's local actuals to the frame's locals by value
(temporaries when a source reads a target) and calls the frame's initialized
body. Locals live in a consequent are carried through any nested antecedent
that assigns locals of its own, and an `if`/`case` condition that names locals
lowers to `IrPropertyNode::LocalIf`. Re-entries with changed non-local actuals
or with locals split over several leading clocks are located limits. A non-signal
`disable iff` condition, and an inherited `default disable iff` (Db
`default_disable`, not for `expect`), become a hidden net driven by a
synthetic process and shared per instance and condition node. `expect` action
blocks lower inline in the calling process after `IrStmt::Expect`, branching on
`IrRuntimeQuery::ExpectOutcome`; other action blocks are spawned processes
that may contain timing controls. A concurrent assertion reached in procedural
code (`assertions/procedural.rs`, SV 16.15.6) registers as an ordinary
assertion with a dense `IrAssertion::procedural` index and lowers to
`IrStmt::QueueProceduralAssertion`; without a clock of its own it takes
`infer_procedure_clock` of `Codegen::procedure_body` before default clocking.
Its `const'` casts and automatic variables (formals of automatic subroutines
included) are saved per instance (SV 16.15.6.1): the statement lowers each
source once in the procedure into `QueueProceduralAssertion::captures`, and
`Codegen::queued_values` turns every read of them while the assertion and its
action blocks lower into `IrSampledFunc::Queued` slot reads; such an assertion
always takes the property engine. An `expect` saves those of its property in
`IrStmt::Expect::captures`. Reads evaluated outside an attempt (sampled value
histories, `disable iff`, clock gates, global clocking futures, procedural
checker assertions) are located rejections; an inferred `edge e` clock is the
event clock of both edges of `e`. Its operands are not implicit sensitivities (S99-D2). Assertion-only `initial` and timing-free `always`
procedures keep the static path. Deferred
assertions retain issue-time values (packed, real, string, chandle/class handle
captures; a method receiver naming static storage is read at maturity with an
issue-time index, others are captured, S36-D3) and Reactive actions under the single-call
contract in process, subroutine, class-method and final contexts, rejecting
automatic/dynamic ref actuals, timing actions and container/event/virtual-
interface action arguments. `disable` of a labeled deferred assertion or of a
procedure's outermost block also emits `DeferredAssertionDisable` (SV 16.4.4).
A module-item deferred assertion uses always_comb sensitivity (SV 16.4.3).
Mailboxes preserve typed copy/identity semantics and delegate waits/cancellation to
runtime queues. Aggregate messages (records, unpacked arrays, queues, dynamic
arrays) go through a lexical native value of the message type
(`collection/native_values/messages.rs`) and the SIM-003/SIM-006 transfers; their
type identity is the static equivalence key `mailbox_message_key` (SV 6.22.2), and
the runtime only compares it. Destinations that are not whole variables receive into
a local and copy out after the retrieval with selectors frozen at the call (a `ref`
argument, Annex G.4); expression-form `try_*` calls that need this are hoisted
before assignments, system-task calls and `if` conditions, and run in place as an
`IrExprKind::Sequence` in loop conditions and steps and in operands that may be
skipped (later `&&`/`||`/`->` operands, `?:` arms; SV 11.3.5); other expressions
reject. `IrMailboxTarget::AtDelivery` destinations (AB-O3):
`mailbox_target_at_delivery` docs. Container kinds keep
distinct storage, key conversion, notification and lifetime rules; another container's admitted operation is not a fallback.
The frontend flattens `c[i][b]` into one select: split indices at the container
depth. A packed select of an element is one read/modify/write with indices and
RHS captured once, written back through the whole-element store. Mailbox element
types come from the DB's captured `T`, never the rendered parameter spelling.
