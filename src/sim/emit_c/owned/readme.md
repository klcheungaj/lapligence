# Structured owned-value emission

The renderer replaces nested allocating expressions with ordered C11 statements.
`Value` records result code, shape and ownership; registered expression scopes and
lexical cells support cleanup on normal exit, suspension and cancellation.
Non-escaping packed, real and native local cells use caller-owned scope nodes
and payloads; escaping or unproven cells retain stable heap owners. Feature guards reject unrepresented ownership paths.

## Responsibility map

| Components | Responsibility |
| --- | --- |
| `owned.rs` | Result records, reusable slots, binding/assignment casts. |
| `pooled.rs` | Pooled scalars: one variable per C type and free slot for the scalars a construct needs while it renders (chain states, indices, select plans, conditions, real and string temporaries, cell addresses), and the frame's one formatter argument array, so a frame does not grow with its body (module docs). |
| `expressions.rs`, `control.rs`, `system.rs` | Expressions, branches and system operations. |
| `narrow.rs` | Narrow trees: pure operators on operands of at most 64 bits, rendered once as one native C expression on the value words and once exactly, behind a test of the leaves' unknown planes (module docs; macros in `rt/value/narrow.h`): on the compact backend in line from both planes when every operator and leaf has a form (`narrow/xforms.rs`), else with the exact calls; a store that takes words is called from both branches. `narrow/xforms.rs` also compares constant case items with a narrow selector, converts narrow values to two states and combines the operands of a short circuit whose right operand has effects in line. |
| `wide.rs` | Wide trees: pure operators on values of 65 to `CLASS_WIDE_MAX_BITS` bits computed on the leaves' A words by the kernels of `rt/value/words.h` behind the narrow trees' test, as operands of narrow comparisons and reductions and as whole store values (`wide_assigned`, through `llg_class_view`). |
| `value_class.rs` | `ValueClass::of`: the value class of a packed type from its width and state kind, and the model prelude's layout checks of the class types in `rt/value/class.h`. |
| `repeated_values.rs` | Typed repeated concatenation appends with per-iteration evaluation and cleanup. |
| `stores.rs`, `statements.rs` | Captured lvalues/masks, writes and lexical/loop cleanup; activation fixed arrays, lexical (`FixedArrayDeclare`) or, when a detached fork branch names them, one object of an owned one-slot frame (`FixedArraySharedDeclare`, `shared_fixed_array`) that branches capture with `llg_frame_capture_object` and address with `llg_frame_object_address`; a fork-join branch borrows the array's address (`captures.rs`). An array formal a detached branch names is copied into such an object at entry and, for outputs, back at return (`model.rs`). |
| `updates.rs` | The brackets around the one call that queues a nonblocking update. |
| `scopes.rs` | Names bound in nested lexical scopes; a lookup does not depend on the depth. |
| `regions.rs` | Value-scope regions: a block or call takes a mark only when code emitted in it registers an owner ([evaluation](../evaluation.md#value-scope-regions)). |
| `outline.rs` | Long statement runs of a body moved into helper functions (C compile time). |
| `calls.rs`, `pure_calls.rs`, `events.rs`, `formatting.rs` | Call/result/address ownership, callback inlining, events and output. |
| `cached_fields.rs` | C-local mirrors of resume-stable frame fields, reloaded after every suspension. |
| `captures.rs`, `event_waits.rs`, `model/callbacks.rs` | Activation frames, wait contexts and evaluator callbacks; the caller frame of an inline-constraint feed (`IrFunc::caller_frame`): the call passes one `_llg_c<slot>` address per borrowed capture (`caller_frame_arguments`) and the feed binds each to the caller's binding name before its body (`bind_caller_frame`), so the body, lowered in the caller's scope, reads the caller's storage in place; caller formals resolve through `Frame::formal_function`. |
| `model.rs`, `model/` | Storage, zero-time initialization, procedures and host lifecycle API. |
| `assertions/`, `assertions.rs`, `assertion_tasks.rs`, `clocking.rs`, `qualifiers.rs` | Sampled/local assertion values, controls, clocking operands and branch diagnostics; the chunk functions that evaluate predicate assertions per leading clock edge in line (`assertions/batch.rs`, `IrAssertion::batchable`). |
| `native.rs`, `strings.rs`, `objects.rs` | Native payloads, byte strings and typed handles. |
| `native_values.rs` | Descriptor tables, registered roots and leaf addresses of native record values (SIM-003). |
| `containers.rs`, `containers/` | Ordered operands, keys, item snapshots and mutations. |
| `input.rs`, `native_tasks.rs` | File/plusarg targets, text, queue/random calls and VPI arguments. |
| `native_access.rs`, `references.rs`, `mailboxes.rs` | Member/ref resolution, retained identities and message transfers. |
| `interface_views.rs` | Views of unpacked interface members (`IrStmt::InterfaceBind`): the storage slot of the instance a handle binds, and the check each use runs before its line. |
| `randomize.rs` | Static `llg_cr_problem_t` tables, per-site solver sessions and the solver-step primitives; the site records (`llg_rand_sites`) through which a shared feed function finds its caller's problem name, session and site string. A feed in plain form costs a call no more than the inline feed it replaced: it takes the site as a `uint32_t`, writes the status through the caller's address, checks no receiver (the call checked it), begins no temporary scope and, without frame cells, marks no frame (its body block takes the one scope mark the inline feed took, and a single-class call site opens no block of its own); every caller lends it a run of its own temporaries (`Frame::lend_feed_temps`) and sizes its scope with `llg_rand_feed_cover` and the feed's `<feed>_temps` constant. Sites a shared feed serves are instance operands of shared bodies (`model/sharing.rs`). |
| `coverage.rs` | Static `llg_cov_type_t`/`llg_cov_group_t` coverpoint, transition and cross tables and the create/option/sample/control/query calls into `rt/coverage/coverage.c` (SIM-044, SIM-045); a sample opens with `llg_cov_sample_begin`, calls `llg_cov_skip` for a history coverpoint whose `iff` is false and `llg_cov_cross_hit` per cross; strobe trampolines and per-instance waiter spawns. With assertion coverage (SIM-046) it also emits the `llg_acov_item_t` and instance tables, their `llg_acov_model` installation, `llg_acov_check` after each immediate assertion and the `llg_coverage_call` of a `$coverage_*` function. FSM coverage (ADV-017) adds the `llg_fcov_fsm_t` table after the signal storage and `llg_fcov_model` after the storage initializers, only when the model has FSMs. Statement coverage (S46-D13) emits one `static uint64_t llg_scov[N]` array, `++llg_scov[k];` where the statement starts (`llg_scov[base + offset]` in a shared body) and the entities' file, line, column, VPI code row and instance packed into an `llg_scov_packed_t` blob (the catalog blob's row layout and varints, `model/vpi/pack.rs`); toggle coverage (S46-D14) the `llg_tcov_signal_t` table after the signal storage and `llg_tcov_model` after the storage initializers. |
| `streaming.rs` | RHS snapshots, sequential selectors, bounds checks and publication. |
| `tests.rs`, `tests/` | Structural, ownership-boundary and actual IR-to-C regressions. |

Packed scanner targets through ref formals use synchronous borrowed views of the
canonical descriptor and captured numeric selection plan. Typed declarations
keep the view alive through argument setup; scanning does not retain the view
beyond the call, and failed conversions leave the selected destination unchanged.

## Verification

[Ownership validation](../../../../tests/readme.md#dynamic-ownership-validation)
distinguishes handwritten C probes from Rust-emitted models and public HDL runs.
Scope/callback tests check every retained descriptor field; array and stream tests
check index cleanup, invalid handles and source-size checks before publication.
Component success is not full HDL or platform acceptance.

```sh
cargo test --lib --no-default-features sim::emit_c
cargo test --lib --no-default-features structured_owned_model_
cargo test --locked --no-default-features --test sim_a_m sim_dynamic_ownership::
```

See [runtime ownership](../../rt/value/ownership.md) and
[feature boundaries](../../../../docs/sim_features.md#selected-profile-acceptance-boundary).

`udp.rs` emits shared immutable combinational truth tables and one borrowed runtime
evaluation per gate. Row count grows data, while executable body size stays fixed.
