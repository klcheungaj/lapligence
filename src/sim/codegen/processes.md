# Lowering: processes, dependencies and initialization

Continuous assignments and comb/latch/implicit-sensitivity processes evaluate at
zero, then wait on RHS/body reads, not their LHS base. A zero-delay continuous
driver whose target storage, or another view of the same alias network, is
also an operand snapshots those operands and repeats in place while one
changed (`collection/continuous_feedback.rs`); a nonconvergent loop stops at
the process step limit. Combinational sensitivity
includes called-function reads and excludes written storage (a whole-array
read keeps its one contents marker above `PRECISE_EXCLUSION_CELLS` cells, see
its docs); plain
`@*` retains call-site behavior. A select reads and writes its longest static
prefix (SV 11.5.3): a constant select below a runtime selector (`v[i][7:0]`)
is bounded by the prefix enclosing that selector, never placed inside it
(`packed_storage_prefix_stop`). String variables and string record members
contribute their change marker. Startup spawn order (T0-D2): comments at the
spawn ordering in `lowering.rs`; SystemVerilog static initializers are no
change (T0-D1). Carry exact always-kind and typed writes through validation;
writer, timing and flip-flop violations reject independently of lint. Ordinary
`always` remains a procedural loop with cooperative, source-located back-edge
budgets, not a comb/run-once replacement. Which of these processes the runtime
evaluates as combinational members, and in which order, is decided from the
lowered processes ([execution](../execution/readme.md), decision T1-D15):
lowering keeps their sensitivity lists and write sets exact and decides
nothing about order.

Final procedures spawn after the run in the order of decision S09-D12:
`collection/final_order.rs` walks the active instance tree once the processes
are lowered (interfaces, then modules, then programs) and orders the lowered
finals; their emission order, and that of every other process, is unchanged.

Preserve program-instance origin and Reactive launch (initials, generate-scope
initials and continuous assignments of a program), rejecting prohibited program
members (also inside program generate scopes) before lowering; `$exit` admission
requires program-process context.
Preserve source-origin classification and declaration lifetime rather than
qualifier spelling. Defaults precede initialization and processes: ordinary nets
start Z, arrays/scalar variables receive their typed fills/initializers, and
resolved defaults/delayed driver X contributions retain their separate phases.
A time-zero process write must win over initialization. Static locals initialize
once in hidden model storage; automatic locals initialize per lexical entry,
including inherited lifetimes and loop/block scopes.
Subroutine calls always use the typed `IrFunc`, timed or disabling included;
there is no call-site expansion (removed by SIM-009-A03). A `ref` formal read by
an event control binds a whole-signal actual statically: each distinct actual
signal gets one cloned task (`task_specialization_watching`, lowered after all call
sites); otherwise the typed body follows whatever its descriptor names
(`IrDependency::RefFormal`): a variable, fixed-array element, class property,
container element (its container's contents marker), member view or unpacked
aggregate (range-precise leaves). Selects, qualifiers, named-event lists, `@*`
and controls reading a subroutine container are process-evaluated. A task
waiting on a native record `ref` formal is a template reached only through
specializations (`waits_on_record_ref`): one binding a declaration's leaves, or
one watching an element, whose formal takes the element reference's marker
(`IrFormal::record_marker`) and whose waits are process-evaluated, so a change of
another element only re-reads the record. A virtual call specializes the family;
a virtual-interface call has no such form and is an error. String and handle `ref` formals
wait on their actual's marker (`IrDependency::NativeRefFormal`); each call
checks its actual has one (`native_ref_actual_observable`). Keep those cases in
that one predicate and record new ones there. A fork-shared string keeps a
marker only when `native_observed` finds a wait that can observe it; waits on
fork-shared strings and handles use `IrDependency::SharedNative`.
An event evaluator reads fork-visible automatics through its context slots:
`event_context_with_aliases` maps the declaring subroutine's local (which
array-element reads name) to the slot, and a joined branch's borrowed capture
stays borrowed even when a detached fork elsewhere shares the cell.
Fixed aggregate projections of static function locals use that persistent signal
as their read/write owner, including tagged-member guards; activation locals do
not name the persistent cell.

Collect parameters and concrete genvars with each generated path.
Subroutine names, prototypes and bodies traverse both generate arrays and
generate scopes recursively, including nested conditional/loop scopes and their
module instances. Fork references to input event formals resolve through typed
event captures before the enclosing task's formal bindings.
Replay deferred initializer calls/child references only after storage/prototypes exist, with
recursion depth reset; fail the whole replay on error. Declaration-call and member
default initialization finish before SystemVerilog processes start, never lazily
on first call. Reject unavailable lifetime/provenance or unrepresented native/
resizable initialization rather than fabricating storage.
Static initializers form one schedule (`lowering/initialization/order.rs`)
sorted by scope and position only (S22-D8): packages, `$unit`, then the
design in post-order; in each the class static properties, then each generate
block in reverse pre-order (`generate_slot`: nested blocks first, the later
sibling first), then the scope's own declarations, each of these its constant
initializers (no call, no variable value read; array queries may name a
variable) first, then the others in declaration order. Classes run at their
first declaration (`class_ranks`: a `typedef class` forward declaration
counts, `Db::forward_typedef`; nested classes at the outer definition); an
instance interleaves the class ranks of its module body and generate blocks
in pre-order (`class_slot`); specializations of one generic class share its
place. Positions come from the
declaring scope's members, and scopes keep the order reserved at collection,
so deferred and late-lowered initializers keep their declaration slot. A
forward read sees what the later declaration holds then (its default value, or
its constant once the scope has started). A static local takes its
subroutine's or procedure's place in the scope, or runs with the scope's
constants when constant, so an earlier caller of a non-constant one reads its
default. Constants folded into storage defaults (`var_inits`, `scalar_inits`:
constant static numeric class properties, constant packed-struct patterns)
hold from the start. Package and `$unit` parameters are
collected before any module initializer folds them. Descriptor-backed fixed
arrays (module, package, function-static and block-static) initialize through
the typed pattern transport as `IrInitStep::Execute` in SystemVerilog and as an
active-region process in Verilog-2001; automatic descriptor locals declare and
initialize on each entry. Class-handle, semaphore, mailbox and string
initializers (module, package, `$unit`, static subroutine and class-method
locals, static class properties) and static native-record locals are
`IrInitStep::Execute` statements in the same schedule, never run-once
processes or first-call code; a handle initializer, and in a model that
observes a stream any declaration initializer with a call, carries its
instance as `random_scope`, so draws and created objects use that instance's
initialization RNG (SV 18.14.1, T1-D3). `initialization/effects.rs` selects the
deferred statements a static initializer can reach and checks them at run time (SV 13.4.4,
S13-D5); `collection/const_writes.rs` rejects modifying built-in
methods on `const` declarations (SV 6.20.6, `Db::is_const_variable`). A name
redeclared in a package or `$unit` scope (a frontend warning) rejects instead
of aliasing storage.

Input links evaluate in the parent scope; selected outputs preserve untouched
bits. Constants/omitted defaults run once; explicit opens ignore defaults. Whole
packed/fixed aggregate refs retain canonical storage and member views without
copy links. Scalar real links use doubles and notify changed dependencies.
A port whose sink can share its source's storage has no link
(`collection/port_aliases.rs`, `collection/nets/port_sinks.rs`): the sink
becomes an alias of the source's root storage. Three forms: an input variable
formal on a whole variable actual (A21-D1) and an output variable actual of a
variable formal that nothing else writes (A21-D3), both by
`collapse_variable_ports` right after the timing metadata; and a `wire`/`tri`/
`logic` net sink that only its port drives, merged with a variable or whole
resolved net source while `build_net_groups` builds the standalone groups
(A21-D2), so the sink never gets a group. A net port whose sink has another
driver or a net type of its own has no link either: `build_net_groups`
merges both nets like an inout connection (`collection/nets/port_merges.rs`,
A21-D4; selected actuals bit by bit, A21-D5), in VPI models too. The link stays when a force/release
names a variable sink (or a net sink of a variable), the types differ, the
sink has an initializer, a net delay, or another driver or type of its own
that no merge covers (a variable), either
instance owns specify paths or timing checks, the design reads
SDF, the model keeps the VPI catalog and the source is a variable, the model
is generated with `--vpi-port-delays`, the sink is a ref-port target, a source that does not start at X has
a time-0 observer of the sink, or a virtual-interface handle writes a
variable sink (found from the owned assignment targets before any body is
lowered, `virtual_interface_written_variables`). For a net source that start
is known only after lowering: `lower_model` lowers again with those
ports kept (`port_collapse_retries`), with converting net ports whose sink a strength
reader names joined (`strength_link_retries`, T1-D13), and again as a VPI
model (variable sinks keep their links, net ports merge; A21-D6) when the
lowered model keeps the VPI catalog (known only after the bodies).
Interface/modport bodies use the actual Slang-bound instance; a simple modport
port resolves to its same-named interface member. Connection indices must be
elaborated constants (including genvars), except a variable output target: it is
an implied continuous assignment (SV 23.3.3.2) whose link re-evaluates its
selectors (decision A19-D95). The local Slang patch admits runtime selects
there and on continuous assignments to variables; `validate_process_semantics`
rejects the latter at the target (SV 10.2 Table 10-1, decision SB-D2) from the
frontend's folded selectors (`Db::runtime_selected_continuous_target`), so a
continuous assignment waits only on its RHS (`continuous_assignment_reads`). Ref,
net, inout and gate terminal connections keep constant selects. A ref actual that selects one leaf of a
record lowered as a concatenation binds to that leaf
(`collapse_concat_reference`), never to an unnamed projection. Descriptor-backed fixed-array ports and
nested member-array outputs reuse the procedural fixed-array assignment owner
(`FixedArrayCopy`/`FixedValueAssign`); never expand a descriptor port per cell.
Precollect hierarchical actual dependencies per instance.

Variable-continuous conflict analysis follows canonical intervals and counts
ordinary assignments/declaration initialization, not force/release/deassign.
The single-writer checks compare only the writers that an interval index by
storage returns (`collection/writer_index.rs`). A check that needs every design
node takes `Codegen::design_nodes`, walked once; facts that need a walk of all
nodes are collected once, never once per construct (`scaling_tests.rs`).
Record and hierarchical member selects keep their declaration's storage class.
Constant-row write precision: `PRECISE_ROW_WRITE_CELLS` and
`array_row_write` docs (`collection/dependencies.rs`); `ir_process_writes`
widens the interval before the IR.
Output ports connected to variables are continuous drivers: constant rows of
dense arrays drive their cells, runtime selects drive the longest static prefix,
constant rows and contiguous constant slices of descriptor storage drive one
cell interval (a slice whose cells are not one interval stays unregistered
rather than a false whole-array conflict); keep disjoint
writers legal and preserve original read sensitivities separately. Zero-delay
continuous drivers of whole descriptor arrays or constant descriptor rows use
the fixed-array assignment owner, never a flattened packed driver.
The always-family single-writer rule counts ordinary assignments only and no
storage declared in a called subroutine (SD10-D1), which no read walk reports
(SD10-D2);
force/release and procedural `assign`/`deassign` are overrides another
process may apply. always_ff admits event triggers and these overrides; only
event-control count, blocking timing and forks are restricted.
Hierarchical structural driver identity includes owner, source and group.
