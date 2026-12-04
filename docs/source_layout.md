# Source layout and ownership

Use [Coding Practices](coding_practices.md) when choosing a module boundary.
A facade owns shared state and presents the existing API; responsibility-named
children implement cohesive parts of that contract. File length is a navigation
signal, not a reason to cut an algorithm or introduce a generic helper module.

## Rust ownership boundaries

| Facade | Implementation domains | Ownership and contract |
| --- | --- | --- |
| [`core/db/database.rs`](../src/core/db/database.rs) | [`database/`](../src/core/db/database/): types, nodes, references, values, assertions, clocking, connections, statement/expression records and importers, capture | `Db` owns the semantic arena. `Db::from_slang` remains the single owned-snapshot import entry point. |
| [`ffi/slang.rs`](../src/ffi/slang.rs) | [`slang/`](../src/ffi/slang/): snapshot, semantics, tokens, diagnostics, values | The facade retains the raw ABI declarations, native static-link attributes, native ownership/cleanup and safe compile entry points. Native access stays inside `src/ffi/`. |
| [`sim/codegen/lowering.rs`](../src/sim/codegen/lowering.rs) | [`lowering/`](../src/sim/codegen/lowering/): assertion/clocking contexts, references, initialization, delays, selections and the domain facades below | `Codegen` owns lowering state and coordinates owned database facts into typed IR; no C source emission or frontend traversal. |
| [`lowering/collection.rs`](../src/sim/codegen/lowering/collection.rs) | [`collection/`](../src/sim/codegen/lowering/collection/): design, locals, classes, aggregates, initialization, nets, ports, gates, signatures, call contracts, arguments, calls, function bodies, processes, captures, dependencies, events, lvalues, names, constants, virtual interfaces, module paths, timing checks, SDF annotation targets and annotations | Collection and wiring share the existing `Codegen` owner; domain methods do not introduce new state owners. |
| [`lowering/statements.rs`](../src/sim/codegen/lowering/statements.rs) | [`statements/`](../src/sim/codegen/lowering/statements/): context, dispatch, declarations, assignments, control flow, events, forks, drivers, assertions, clocking, formatting, system tasks, memory-file tasks, calls | `EmitCtx` coordinates procedural lowering and its activation context. |
| [`lowering/expressions.rs`](../src/sim/codegen/lowering/expressions.rs) | [`expressions/`](../src/sim/codegen/lowering/expressions/): dispatch, operations, casts, aggregates, streaming, membership, array queries, system functions, external input | Expression metadata and typed conversions are decided during lowering. |
| [`lowering/containers.rs`](../src/sim/codegen/lowering/containers.rs) | [`containers/`](../src/sim/codegen/lowering/containers/): initialization, patterns, indexing, queries, fixed arrays, streaming, assignments, methods, callbacks | Container operations preserve typed storage and existing alias/callback contracts. |
| [`lowering/objects.rs`](../src/sim/codegen/lowering/objects.rs) | [`objects/`](../src/sim/codegen/lowering/objects/): classification, initialization, classes, virtual interfaces, mailboxes, processes, enumerations, handles, strings, queries, assignments, methods | Non-integral values remain distinct from packed-bit storage. |
| [`lowering/randomization.rs`](../src/sim/codegen/lowering/randomization.rs) | [`randomization/`](../src/sim/codegen/lowering/randomization/): sites (class, inline and scope randomize, hooks, solver feeding), problems (constraint expressions to solver nodes), templates (arrays, `foreach` and `rand` object members as problems with units), modes (`rand_mode`/`constraint_mode` bits) | One `IrRandProblem` per class and selection (a shared feed function each call site calls with its own site record), per inline-constraint call site and dynamic class case (a feed of its own, lowered in the caller's scope, that borrows the caller storage the block names: `randomization/caller_frame.rs`), or per scope call (fed in place); random variables are placeholders while constraints lower, so constraint semantics reuse ordinary expression lowering. |
| [`sim/sdf/mod.rs`](../src/sim/sdf/mod.rs) | [`sdf/`](../src/sim/sdf/): lexer, numbers, conditions, syntax, parser, annotation targets, resolution, plans, valuing (`apply`) | Streaming SDF 2.1/3.0 reading into owned plans, valued per call; names match only the in-memory targets. |
| [`sim/ir.rs`](../src/sim/ir.rs) | [`ir/`](../src/sim/ir/): constants, expressions, lvalues, calls, statements, events, assertions, processes, functions, initialization, storage, VPI, randomize problems, containers and objects | The facade retains `IrModel` and re-exports the existing typed operation API. |
| [`sim/execution.rs`](../src/sim/execution.rs) | [`execution/analysis.rs`](../src/sim/execution/analysis.rs): coroutine membership, suspendable call graph, call-site anchoring and resume numbering; [`execution/combinational.rs`](../src/sim/execution/combinational.rs): combinational members and their ranks | `ExecutionModel` owns executable blocks, validated effect summaries and the deterministic stackless-emission side table. |
| [`ir/validate.rs`](../src/sim/ir/validate.rs) | [`validate/`](../src/sim/ir/validate/): tables, dependencies, values, expressions, calls, lvalues, events, statements, initialization, file input | Validation shares its original model/context owner and runs at the same pipeline boundaries. |
| [`sim/opt/passes.rs`](../src/sim/opt/passes.rs) | [`passes/`](../src/sim/opt/passes/): constants, traversal, folding, identities, control flow, storage | Passes transform typed IR without recomputing wake behavior or changing scheduling ownership. |
| [`emit_c/model.rs`](../src/sim/emit_c/model.rs) | [`model/`](../src/sim/emit_c/model/): interfaces, classes, assertions, storage, VPI, functions, DPI, processes, initialization | Render model declarations and process scaffolding from checked execution data. |
| [`emit_c/statements.rs`](../src/sim/emit_c/statements.rs) | [`statements/`](../src/sim/emit_c/statements/): assertions, system tasks, events, formatting, callbacks, force | Render statement operations without database access or new semantic decisions. |
| [`emit_c/expressions.rs`](../src/sim/emit_c/expressions.rs) | [`expressions/`](../src/sim/emit_c/expressions/): queries, system functions, input, lvalues, casts, assignments, calls | Render typed expressions and their recorded representation. |
| [`config/`](../src/config/) | `paths.rs` (lexical paths, globs, discovery), `schema.rs` (raw serde tables), `resolve.rs` (validation, path resolution), `load.rs` (bounded reads, error context), `tests.rs` | `llg::config` owns the `llg.toml` schema shared by `llg` and `llg_ls`; `mod.rs` holds the resolved types and defaults. Binaries add no TOML parsing. |
| [`llg_ls/module_explorer.rs`](../src/bin/llg_ls/module_explorer.rs) | [`module_explorer/`](../src/bin/llg_ls/module_explorer/): catalog, budget, content, hierarchy, compatibility, presentation, types | The facade coordinates owned feature data and keeps protocol entry points stable. |

Children use the facade's shared types and narrowly scoped implementation
methods. An item moved below its former module may need `pub(super)` or
`pub(in super::super)` to retain access within that original owner; that is not
a reason to make it public outside the owner. Preserve public import paths with
facade re-exports, and keep data layouts, attributes and ownership invariants
with their types. Use ordinary module declarations in binary targets, not
`#[path]` shortcuts.

## C runtime source organization

The legacy value, scheduler and container implementations use **private source
fragments of one translation unit each**, not independently linked modules:

- [`llg_value.c`](../src/sim/rt/llg_value.c) includes
  [`llg_value_prelude.c`](../src/sim/rt/llg_value_prelude.c) and
  [`value/`](../src/sim/rt/value/) fragments for exact-width storage ownership
  and the existing four-state operations.
- [`llg_rt.c`](../src/sim/rt/llg_rt.c) includes
  [`llg_rt_prelude.c`](../src/sim/rt/llg_rt_prelude.c) and
  [`scheduler/`](../src/sim/rt/scheduler/) domains for state, process lifecycle,
  waits, dependencies, net updates, time, formatting, file/memory input,
  assertions and scheduling.
- [`llg_container.c`](../src/sim/rt/llg_container.c) includes
  [`llg_container_prelude.c`](../src/sim/rt/llg_container_prelude.c) and
  [`container/`](../src/sim/rt/container/) domains for value descriptors,
  dynamic arrays, queues, pinned queue references and associative arrays.
- [`llg_constraint.c`](../src/sim/rt/llg_constraint.c) includes the
  [`constraints/`](../src/sim/rt/constraints/) solver fragments (classification,
  bit-blasting, exact BDD counting and sampling, CDCL search fallback,
  layered solving) behind
  `randomize()`; it depends on no other runtime module.

The standalone compact value backend in
[`value_gmp/`](../src/sim/rt/value_gmp/) has its own header and separately compiled
storage, logic, arithmetic, shifts/reductions, comparison/membership, selections,
references, assembly, consumer bridges, net adapters, real/time, formatting/index
and limb-kernel units. Its optional GMP dependency is confined to the limb kernel;
[`rt/gmp.rs`](../src/sim/rt/gmp.rs) embeds the bundled `vendor/gmp` subset, with
its CMake recipe and generated tables in [`rt/gmp/`](../src/sim/rt/gmp/).
Native probes in `tests/runtime_value_storage/`
link it beside live legacy for differential checks; experimental generated-source
selection embeds it behind the unchanged facade, with legacy as the default.

The legacy facades preserve declaration order and private `static` state. The prelude
files stay beside the public headers so direct source-tree inclusion retains
header-relative lookup. Do not compile a fragment separately, add fragments to
CMake source lists, or export scheduler globals to connect them.

[`rt/mod.rs`](../src/sim/rt/mod.rs) embeds each ordered list with
`concat!(include_str!(...), ...)`. `value_sources()`, `runtime_sources()` and
`container_sources()` still return a header and one flat implementation string.
Selected value exports additionally carry the backend headers at their relative
`value/` or `value_gmp/` paths and compact translation units through
`value_backend_sources()`. Scheduler/container fragments remain flattened. Keep the facade include
order and embedded list synchronized; [`rt/tests.rs`](../src/sim/rt/tests.rs)
checks that relationship without compiling C.

The value, string, random, VPI, coroutine and waveform sources retain their
separate translation-unit contracts. Vendored frontend, GTKWave, zlib
(`vendor/zlib`) and GMP (`vendor/gmp`) sources are not reorganized by this layout.

## Test organization

- [`tests/lsp_stdio.rs`](../tests/lsp_stdio.rs) owns the framed stdio client,
  process setup and common assertions. [`tests/lsp_stdio/`](../tests/lsp_stdio/)
  groups wire-level regressions by diagnostics, workspaces, configuration,
  dependencies, lifecycle, navigation, tokens, rename, explorer and recovery.
  Its explicit `#[path = "lsp_stdio/..."]` declarations are integration-test
  crate paths, not binary-module shortcuts.
- [`features/tests.rs`](../src/bin/llg_ls/features/tests.rs) keeps common feature
  fixtures; [`features/tests/`](../src/bin/llg_ls/features/tests/) groups analysis,
  bindings, requests, configuration, fallback and source-coordinate regressions.
- Larger inline unit-test modules live in a sibling `tests.rs` (or
  `cast_tests.rs`) under their owning facade. Keep their `#[cfg(test)]` gate,
  module identity, fixture bytes and source-relative include paths intact.

The split stdio and feature suites add a domain component to full test names;
exact-name filters must include it. Integration-test binary names stay the same.

See [testing methodology](../tests/readme.md) for execution commands and
platform limitations. A source move must not change independent HDL oracles,
error expectations, optimizer-mode coverage, or runtime sanitizer settings.

## Documentation

| Document | Content |
| --- | --- |
| [readme.md](../readme.md) | Build, `llg` and `llg_ls` usage, environment variables |
| [config.md](config.md) | `llg.toml` schema and precedence |
| [cross_platform.md](cross_platform.md) | Windows/macOS/musl/arm64 pitfalls and platform layers |
| [coding_practices.md](coding_practices.md) | Coding practices and module boundaries |
| [sim_features.md](sim_features.md) | Simulator feature status (the only checklist) |
| [sim_data_semantics.md](sim_data_semantics.md) | Data and expression semantics reference |
| [lrm_decisions.md](lrm_decisions.md) | LRM decision register |
| [time_zero_initialization.md](time_zero_initialization.md) | Time-zero initialization |
| [sim_performance_tradeoffs.md](sim_performance_tradeoffs.md) | Simulation speed versus model compile time |
| [known_issues.md](known_issues.md) | Deferred limitations |
| [messages.md](messages.md) | Message layout, tools and the id catalog (generated) |
| [semantic_tokens.md](semantic_tokens.md) | `llg_ls` semantic token requirements and client mappings |
| [sim/codegen/](../src/sim/codegen/readme.md): [calls](../src/sim/codegen/calls.md), [events](../src/sim/codegen/events.md), [nets](../src/sim/codegen/nets.md), [processes](../src/sim/codegen/processes.md), [services](../src/sim/codegen/services.md), [values](../src/sim/codegen/values.md) | Lowering contracts by domain |
| [sim/emit_c/](../src/sim/emit_c/readme.md): [evaluation](../src/sim/emit_c/evaluation.md), [storage](../src/sim/emit_c/storage.md) | Emission contracts |
| [sim/rt/process_abi.md](../src/sim/rt/process_abi.md) | Generated process ABI between emitter and scheduler |
| [sim/rt/io.md](../src/sim/rt/io.md), [values.md](../src/sim/rt/values.md), [scheduler/control.md](../src/sim/rt/scheduler/control.md) | Runtime I/O, value-owner and stop/assertion contracts |
| [sim/rt/value/facade.md](../src/sim/rt/value/facade.md), [ownership.md](../src/sim/rt/value/ownership.md), [value_gmp/facade_audit.md](../src/sim/rt/value_gmp/facade_audit.md) | Packed-value facade, ownership and compact-backend checklist |
| [tests/readme.md](../tests/readme.md), [tests/ci.md](../tests/ci.md) | Test methodology, commands and CI rules |
| [patches/README.md](../patches/README.md) | Vendored patch preparation |
| [perf/README.md](../perf/README.md) | Performance measurement |

Module contracts live in the `readme.md` beside each source directory; agent
rules live in the `AGENTS.md` files, starting at the repository root.
