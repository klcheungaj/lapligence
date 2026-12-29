# Lowering domains

`lowering.rs` owns `Codegen` state; responsibility-named child modules lower owned
semantic nodes into typed IR. C generation belongs to `emit_c`, not these modules.

| Domain | Responsibility |
| --- | --- |
| `collection/` | Instance/storage discovery, fixed layouts/defaults, initialization, ports, canonical nets and selected projections. |
| `statements/` | Assignments, source-loop control, process bodies, subroutine calls and procedural drivers. `statements/nba_merge.rs` drops, on the finished model, a nonblocking update that a later one to the same constant packed target or array element overrides in the same process turn, across updates, blocking stores into other storage and branches of such statements, where no per-write consumer can see it (FIN-001 O2, T1-D11). `statements/nba_shadows.rs` then gives a static nonblocking shadow to each packed variable whose every write is an untimed nonblocking assignment of one module `always` procedure, and a table of them to each small array whose every write is such an assignment of an element, under the same exclusions (`IrModel::nba_shadows`, `IrModel::nba_element_shadows`), using the storage reference walk of `opt/passes/storage.rs` to find every write (F2). `statements/member_cells.rs` lowers a statement that names a container member of a member-array cell selected at run time below 16 cells once per cell, with the index pinned for `eval_bound_i128`, and once with an empty stand-in for an index that selects no cell. |
| `expressions/` | Typed values/conversions, conditionals, ordered predicates, patterns, `inside` and fixed reductions. |
| `containers/`, `objects/` | Admitted container/object operations and typed native boundaries. |
| `randomization/` | `randomize()`/`std::randomize()` sites, constraint problems for the C11 solver and `rand_mode`/`constraint_mode` state. |
| `coverage.rs` | Constructed covergroups (SIM-044, SIM-045): synthetic instance class layouts, coverpoint bin tables (19.5-19.5.6), crosses and select expressions (19.6), option checks (19.7), `sample` methods, sampler processes, per-instance event waiters and block-event samplers, `new`, method calls and coverage queries. Declarations never constructed or called produce nothing. |
| `coverage/code.rs` | Statement and toggle coverage (S46-D13, S46-D14): which kinds a model collects (a `$coverage_*` call naming them, or the VPI catalog), the statement entities and their hits, the toggle signals and their catalog rows. A model without either is unchanged. |
| `coverage/transitions.rs` | Transition bins (19.5.1) as compile-time automata: value classes, per-step accept sets, repetition states, `[]` expansion, coverable-sequence counts and `detect_overlap` pairs. |
| `evaluation_order.rs` | Operand order where the standard leaves it open (decisions EO-D1 to EO-D4): which statements have an effect another operand can observe, nested assignments run first (a mutation, the statement form from a temporary, or the statement form reading an unpacked target again), input actuals evaluated before a later inout or `ref` actual, and where the handles and targets of class properties and the indices of a packed member target of a container record element are located. A statement without such an effect lowers as before. |
| `plain_groups.rs` | Plain net groups (SB-D6): after every body is lowered and the net delay layout (`net_delay_layout.rs`) is assigned, a group whose every bit has one strong, undelayed continuous driver and nothing that reads its drivers or strengths is marked `IrNetGroup::plain`; its drivers then store into the resolved value. The reasons a group keeps its slots are `Kept`; every write that is no driver site's own (forces, releases, clocking drives, also through a virtual interface, lvalues in a continuous value, in any body) comes from the storage reference walk of `opt/passes/storage.rs`. |
| `copy_forward.rs` | Copy forwarding (T1-D20): in `finish_generation`, once the VPI catalog and coverage tables are settled and only in a model with neither them nor waveform support, a zero-delay continuous assignment of a module instance whose value is a storage select (a copy) loses its process and its target's storage when only processes of that instance name the target, by value reads or in the sensitivity list of a continuous assignment, gate, `always_comb` or `always_latch` without a delay: readers read the copy's value expression and wait on its sensitivity, and chains collapse. The storage reference walk (`opt/passes/storage.rs`) finds the readers and writers; `CopyFacts`, taken from the DB before it is released, marks the net arrays the design names only through constant element selects and the signals a hierarchical name, assertion, sampled-value function or clocking block names. |
| `array_markers.rs` | Which unpacked arrays keep a contents marker (`IrArray::contents_marker`) and which have waits on single cells (`IrArray::cell_waits`), on the optimized model just before rendering: an array that a dependency reads as a whole (`IrDependency::ArrayContents`: a run-time index or whole-array read in a wait, sensitivity, force or monitor) or that a virtual-interface storage slot binds keeps the marker; readers of a constant cell wait on the cell, so every other array has no change marker at all. The dependencies come from the storage reference walk of `opt/passes/storage.rs`. |
| `nesting.rs` | Which node is inside which, and the innermost of a set of nodes around a node, without walking the parent links. `collection/lexical_scopes.rs` finds the declaration a name in a block or loop means with it. |
| `checkers.rs` | Checker instances (ADV-015): the 17.5 checker `always` statement restrictions, the 17.7.1 assignment rules, run only when the design instantiates a checker; `checkers/free_variables.rs` plans free variables (random initializers, active set) before any read is lowered and, after the assertions, builds one solve callback (`randomization/free_variables.rs`) and `IrFreeSet` per checker instance. `checkers/procedural.rs` lowers a procedural checker statement: the hierarchy walk skips the static assertions of procedural instances and of the static checkers nested in them, and the statement registers them as procedural assertions of its procedure and queues them (17.3.1). Checker processes run in Reactive (`IrProcess::set_checker`); formal reads become `$sampled` reads of their actuals through `Codegen::checker_sampling` and `Db::checker_actual`, and `$inferred_clock`/`$inferred_disable` resolve to the instantiation context in `clocking_context.rs` and `assertions.rs`. |
| Assertion, clocking and event helpers | Sampling/evaluator contexts, sequence plans, qualifiers, captures and regions. |

Fixed-value collection preserves immediate rows/members, declaration order and
state domains. Assignment plans distinguish frozen positional targets from
streaming selectors that can observe earlier unpacked fields. Packed selections
retain every intermediate bound; memory views distinguish HDL addresses from
physical strides. Subroutine lowering retains activation-relative storage,
reference identity and static/automatic initialization. Static fixed-array
locals use one persistent signal per declaration and instance, shared by
subroutine writes, delayed NBAs and hierarchical fixed selections.
`initialization/order.rs` orders all static declaration initializers by the
static declarations they read (through called functions too), with collection
declaration order as the tie-break.

Electrical storage uses maximal adjacent runs whose member mappings, driver
ranges, force targets and effective type/delay agree. The partitioner in
`collection/net_partition.rs` serves arrays and scalar/vector alias networks;
whole vector nets keep their existing wide storage. Declared shapes remain
separate bit bindings, and contributions select contiguous RHS ranges before
resolution. New net topology belongs in the partitioner's source inventory.
Net-array cell sources are indexed once per lowering, so whole-array drivers
stay linear in the cell count. `collection/net_cells.rs` runs first: cells that
no driver, alias, selected inout connection or force target reaches (with their
whole-array inout peers) become typed constant runs (`IrNetArray`) and never
enter the bit-level graph; one representative per class shape enters the type
plan.

Continuous positional patterns publish each leaf as its own contribution,
including leaves that name alias views, net-array cells or their selected bits.
`collection/continuous_feedback.rs` repeats a zero-delay driver in place when
its own write can change one of its operands; other drivers keep the plain
sensitivity loop.
`collection/strength_views.rs` maps a `%v` operand to the resolved group bits
it reads and creates, on first use, a two-state strength-view signal for each
of those groups; nets that no `%v` reads have none.

Packed record member selections use the recursive descriptor and guarded typed
selection steps, including runtime indexed part-selects. Fixed record net arrays
map member paths and declared coordinates to canonical electrical bits before
range partitioning and driver planning; member selection materializes the selected
interval rather than the complete cell. Net admission excludes recursively nested
unpacked unions in the SystemVerilog-2009 profile. These paths reuse the existing
storage, validation, dependency and owned-emission operations.

Selected module references normalize to canonical storage plus ordered packed
selection steps. Composing bit, part and indexed selections preserves each
intermediate bound, including fixed-array element/member roots.
`two_state_selects.rs` gives a select of a two-state value its state domain
unless every position is known to lie inside the value (S07-D7). Selections of a
whole multidimensional packed value, or of a packed array of records, address
whole elements through `packed_geometry.rs`; an in-range constant chain lowers
to one part-select of its root and one runtime step to an indexed part-select.
A member of such an element (`ps[i].hi`) is one more constant step of the
chain; a runtime element LSB absorbs the member offset, so it stays one indexed
part-select. Members of unpacked-array elements of packed arrays and of
packed-array structure members project through `fixed_projections.rs`. The same typed
projection supplies reads, mutations, NBA capture and call copy-out; module
connections require constant selectors and keep subroutine ref-actual legality
separate.

Overloaded updates (IEEE 1800-2009 11.11) whose value is used or whose target
selector has side effects arrive as `OverloadUpdate`/`OverloadPostUpdate`
assignments: the target, and the bound function's call whose `OverloadCurrent`
operand reads the target's current value. They lower to the ordinary
`IrExprKind::Mutation` (the call is its value, the operand its
`_llg_mut_current` capture), so the target resolves once; an unpacked record's
leaf `Stream` is admitted as a mutation target only here. Targets above the
packed value limit or with native members have no such capture: as the
right-hand side of an assignment with side-effect-free selectors they lower to
a block that runs `A = f(A, ...)` with `OverloadCurrent::Target` mapping the
operand back to the target (a native temporary keeps a postfix value), and
every other once-bound form is rejected with a specific error.
Statement-position updates with side-effect-free targets, including `for`
steps, arrive from the frontend as ordinary `A = f(A, ...)` assignments.

See [lowering overview](../readme.md),
[execution model](../../execution/readme.md),
[feature boundaries](../../../../docs/sim_features.md) and
[source layout](../../../../docs/source_layout.md).

Descriptor-backed fixed patterns construct a lexical snapshot before publication.
Scalar defaults and uniform replications retain sparse defaults; resolved shared
positions become a default plus exceptions, and nonuniform replications use typed
loops. Value captures precede all scratch writes; blocking/NBA copies reuse the
fixed descriptor lifecycle and per-cell publication. Array-valued items requiring
oversized selected views remain subject to the descriptor transport limits.
Packed pattern keys use the captured immediate element type; equivalent
non-nominal integral types match structurally while enums retain nominal identity.
