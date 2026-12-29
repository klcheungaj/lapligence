# Dynamic runtime ownership checks

This standalone C11/CMake project tests production `sv4_t`, containers, retained
scheduler state, VPI, waveforms and cancellation-safe scopes. It needs no Rust,
Slang or HDL; `tests/runtime_value_storage.rs` invokes the same CTest project.
All C probes here are handwritten, including those named `generated_*`.

The Rust launcher bounds configure and CTest to 180 seconds each. Its native
build has a separate 600-second limit to accommodate compiler contention on
shared hosts; timed-out stages still terminate their descendant processes.
Individual CTest probe deadlines remain in force. Set
`CMAKE_BUILD_PARALLEL_LEVEL` to bound native build jobs (for example, `6`).
The launcher also builds the strict-warning runtime targets
`owner_probe_debug_rt` and `vpi_ownership_probe` in a Release configuration,
because the optimizer's flow analysis reports maybe-uninitialized reads that
a Debug build cannot see.

## Native run

```sh
cmake -S tests/runtime_value_storage -B target/storage-tests -DCMAKE_BUILD_TYPE=Debug
cmake --build target/storage-tests --config Debug
ctest --test-dir target/storage-tests --build-config Debug --output-on-failure
```

Full coverage needs a C11 compiler, CMake, threads and zlib. Scheduler/VPI/process
probes use portable `llg_co` frames on every C11 host.
Use a native compiler environment on Windows and supply zlib's location if needed.
For value/storage/container-only checks:

```sh
cmake -S tests/runtime_value_storage -B target/storage-core -DLLG_STORAGE_TEST_WAVEFORMS=OFF -DLLG_STORAGE_TEST_SCHEDULER=OFF
cmake --build target/storage-core --config Debug
ctest --test-dir target/storage-core --build-config Debug --output-on-failure
```

The Debug configuration carries debug information (`-g`, MSVC `/Z7` and a
`/debug` link) unless `-DLLG_STORAGE_TEST_DEBUG_INFO=OFF`; the Rust test passes
`OFF` unless `LLG_TEST_DEBUG_INFO=1`. Optimization, `/RTC1`, `assert()` and the
`LLG_CO_DEBUG` probes are the same either way, and sanitizer builds always keep it.

Do not pass the removed `LLG_STORAGE_TEST_MODEL_WIDTH`. Narrow/wide values share
the dynamic ABI, not a model-width allocation capacity.

## Sanitizers

```sh
cmake -S tests/runtime_value_storage -B target/storage-asan -DCMAKE_BUILD_TYPE=Debug -DCMAKE_C_COMPILER=clang -DLLG_STORAGE_TEST_SANITIZERS=ON
cmake --build target/storage-asan --config Debug
ASAN_OPTIONS=detect_leaks=1:halt_on_error=1 UBSAN_OPTIONS=halt_on_error=1 ctest --test-dir target/storage-asan --build-config Debug --output-on-failure
```

The component sanitizer lane includes process suspension, cancellation, anchored
and arena calls because `llg_co` has no alternate native stack. Counts depend on enabled
capabilities; check the exact inventory rather than assuming a fixed count.

## Coverage

| Probe / group | Contract |
| --- | --- |
| `narrow_differential_probe.c` | The native narrow-value macros of `value/narrow.h` against the exact routines of the selected backend (`facade_compare_narrow_legacy`, `_portable`, `_gmp`): every operator at every operand width 1 to 64 and both signs, on edge values and fixed-seed random values, with the emitter's operand extension; the word a model tests is nonzero exactly for an operand with X or Z or of another width or sign than planned; a run-time select index passes the range test exactly when the exact select is known; slices of values wider than a word across word seams; the in-line forms (`LLG_NX_*`) on operands with X and Z, composed as `emit_c/owned/narrow/xforms.rs` composes them, on every pair of bit values (all 16, and the 9 without Z) at every width and sign and on random operands, in the general form and in the one for operands without Z. |
| `wide_differential_probe.c` | The word kernels of wide values in `value/words.h` against the exact routines of the selected backend (`facade_compare_wide_legacy`, `_portable`, `_gmp`): every operator a wide tree evaluates (bitwise, add and subtract, constant shifts, extension, part selects and concatenation, comparisons and reductions) at 65 to 4096 bits across word seams and both signs, on edge and fixed-seed random values; the in-place A plane read and the unknown test, nonzero exactly for a value with X or Z. |
| `consumer_bridge_probe.c` | Allocation-free masked/range compare/copy/fill at unaligned offsets and 0/31/32/63/64/65/129/257-bit boundaries; foreign 32-bit record strides, partial imports, copied A/B snapshots, zero-extended text and modular digit parsing. |
| `neutral_access_probe.c` | Neutral shape/state/word/range mutation at 0..1,048,575 bits; literal Rust/DPI/VPI encodings, source-sign cast versus requested-sign resize, two-state coercion and independent/self-alias owner operations. The standalone compact probes exercise its V01 bridge independently. |
| `allocation_failure_probe.c` | Injected allocation failure in constructors, wide clones, X/Z results and queue element capture ends with the selected backend's fatal diagnostic. |
| `storage_probe.c` | Legacy only: exact contiguous planes, masking, independent clone/copy/move, repeated destruction, 10,000 replacements, zero/exclusive widths and failure-atomic OOM. Fatal cases require specific diagnostics. |
| `stream_preflight_probe.c` | INT64 endpoints, declared bounds/traversal, unknown selectors, source-size rejection including later short segments, and zero remaining packed owners. |
| `array_conditional_probe.c` | Immediate-element equality/defaults versus packed mux, mixed X/zero defaults, aliased inputs, boundary/max widths, independent results, 10,000 replacements and malformed shapes. |
| `four_state_probe.c`, `value_ownership_probe.c` | Independent scalar state/sign tables, casez/casex, mixed widths through 4,097 bits, equality/mux/arithmetic/selections, widths 0..257, maximum values, conversion, nonmutation and steady ownership. |
| `udp_probe.c` | All five input masks, Z-as-X, first matching row, unmatched X, independent results and 10,000 ownership cycles. |
| `container_ownership_probe.c` | Recursive copies, alias-safe replacement, queue shifts/pops/pinned detached refs, normalized associative keys/defaults and teardown. |
| `assoc_tree_probe.c` | Associative-array entry tree: random integral, wide, wildcard and string keys against a reference (lookups, neighbors, positions, both traversal directions), structure checks (separator order, subtree counts, leaf links, no empty node), ascending/descending/random fills keeping leaves full or half full and drains to empty, copy/merge/equality of large arrays, and the recursive element kind. |
| `container_values_probe.c` | SIM-006 whole record elements (push/insert/pop, in-place member writes, missing-element defaults), associative element creation and invalid keys, counted process and event handle elements through the handle hooks (including associative writes and defaults, SIM-015), the forget hooks for the packed and real leaves of popped, deleted and overwritten records, repeated deletion, and queues and dynamic arrays nested in values (`llg_nested_seq_t`): aliases sharing one element's storage, the append at a queue's size, in-place whole stores under a pin, a pinned element outliving its deletion, bounds and queue/dynamic conversion on copies. |
| `method_gather_probe.c` | SIM-019 array-method result helpers: gathering elements or keys by ordinal positions (out-of-range and unknown positions skipped, aliased destination), hashed unique positions over packed (X as its own key), string and real keys (each NaN distinct), stable sorts by precomputed packed and string keys, and a stale key count leaving the receiver unchanged. |
| `native_value_descriptors_probe.c` | SIM-003 descriptor validation (unknown kinds, zero widths and nominal ids, mismatched, zero or overflowing counts, cycles, nesting beyond 64), DEEP/IDENTITY/BORROWED copy policies, defaults, independent nested copies, borrowed foreign chandles that are never freed, 1,000 construct/copy/destroy rounds, failure-atomic copies under injected item-allocation failure, identity tracing and root registration. |
| `port_net_collapse_probe.c` | All seven runtime kinds at 1/65/129 bits, strengths/defaults/release, delayed alias/array publication and zero owners; no frontend policy or stack switching. |
| `scheduler_ownership_probe.c` | Captured/masked NBA, the nonblocking record pool (a burst of 100,000 records reused by the next one without an allocation and freed within two idle trim windows; under random demand with delayed updates and rare bursts the records, open and pooled, never outnumber the most open within the current and the previous window; cleanup frees the rest), scopes/frames (the address index under random removal and churn: load limit, tombstones reclaimed in place without growth, a scope reopened at its address reusing its slot, address bounds and absent addresses within them), inertial/force state, sequence locals/endpoints, sampling, mailbox cleanup, wide formatting, plusargs and exact time scaling. |
| `coroutine_ownership_probe.c` | 1,000 actual yields and completion/cancel unwind, repeated 50 times. |
| `coroutine_chunk_cache_probe.c` | Stackless arena chunk reuse, byte-cap enforcement, cumulative counters and teardown release. |
| `coroutine_debug_probe.c` | Debug root/fork payload poisoning, root/static/anchor liveness failures (including the root while an anchor is active), invalid/poisoned dispatch state, finished/reentrant chain aborts and an exiting-process service call; a cancelled arena chunk is reused by a valid new activation. Failure cases require nonzero exit and the production diagnostic. |
| `coroutine_mode_model.c` | Both debug/release model/runtime link mismatches, separately through startup and arena symbols; successful matched-mode execution is covered by the scale probes. |
| `fork_group_scale_probe.c` | Indexed ordinary/triggered event swap removal and duplicate registrations; reverse removal, FIFO starts, wait fork, disable fork, parked teardown and one blocking boundary per new group at 100,000/200,000 children in release/debug modes; CPU-time scaling below 3.6× for 2× population (reverse removal on 4× larger populations because it finishes in ~10 ms) and clean teardown. Each case alternates the small and large measurement order, keeps minima, passes once they satisfy the limit after three rounds and otherwise re-measures up to 16 rounds or 20 s of measured CPU time; a case whose minima still miss the bounds is measured again from fresh minima, up to three attempts, so contention noise (which only adds CPU time, and more to the larger working set) is rejected and only a ratio that stays super-linear in every attempt fails. Each sample repeats its case until it spans 32 ticks of the process CPU clock (whose resolution the probe measures; 15.625 ms on Windows, 1 µs from `clock()` elsewhere), and a ratio at or below 1.3 fails as an unresolved clock. `fork_group_scale_coarse_clock` runs the reverse-removal case on a clock quantized to 31.25 ms (`probe_cpu_time_coarse.c`) on every host. |
| `coroutine_scale_probe.c` | 8 MiB transient release, 32 simultaneous dynamic callees, eight suspend/return/park rounds in release and debug modes: 224 warmed calls reuse chunks with no new system allocations/frees, each parked chain has no arena chunks, and cleanup releases the shared cache. |
| `vpi_ownership_probe.c` | 129-bit X/Z puts/gets, 65,537-bit text scratch, result replacement, call cleanup and ten reinitializations. |
| `waveform_snapshot_probe.c` | Ring wrap/move clearing, mutation-after-capture, VCD/FST values, wide views, ignored/error events and pending close/reinit. |
| `waveform_wakeup_probe.c` | Two-second sweep of single-event publications across the writer's park sequence; any publication left unconsumed while the writer waits is a lost wakeup. |
| `wait_inline_probe.c` | Zero per-wait allocations after source/table warmup, 64/65-bit fallback, copied specs/nested dependencies, X/Z edges and levels, live snapshot widening (not under `LLG_CO_DEBUG`, whose static-shape check stops a store that changes a width), re-arm across timed/signal/event/heap paths, cancellation and teardown. |
| `retention_probe.c` | 2,000 steps of completed active/reactive/detached top-level spawns with pending same-slot NBAs leave only the driver registered after every step while the writes still commit; a completed parent survives exactly until its join_none child finishes; a `$past` domain over 1,000 clock steps with same-step glitches keeps at most its declared tick depth plus the current step and matches an independent oracle; value-only sampling registration is promoted, not duplicated. |
| `gc_probe.c` | SIM-018 collector on the production runtime: 1,000 unreachable two-object cycles and a self-cycle reclaimed while a rooted 100-node list survives; pins (double pin, release, non-objects), interior payload addresses and scoped handle cells as roots; a suspended process's frame map keeps its cycle under stress/verify while an unmapped frame's cycle is condemned; an injected failure at every collector allocation (mark stack, interior set, dead list, condemned list) abandons the collection with every object intact and a doubled threshold, and a failed index compaction keeps the committed sweep; 300 collections across an epoch wrap with bounded index capacity; threshold/growth/disable policy; teardown finalizes every live and condemned object once with zero value owners. |
| `scheduler_lists_probe.c` | 20,000 process slots, signal subscribers, dependencies and activations; lowest-hole reuse, reverse wake order, duplicate dependencies, current/next removal during nested publication, process awaits, cancellation and retained-handle teardown. |
| `dependency_route_probe.c` | The gate of marker routing on a deferred write (`publish_routes_markers`): storage whose dependency-index bucket holds only another storage's binding routes nothing, a bound storage or an array contents marker routes. |
| `clocking_index_probe.c` | Exact clock descriptor lookup, registration (unregistered publication records nothing), address bounds of the registered descriptors (storage outside them is forgotten without a probe), growth/tombstones/removal, freed/reused scopes, retained NBA lifetime, registrations surviving time advance with expired occurrences, persistent sequence ticks, four-state and multiple edges, teardown. |
| `address_filter_probe.c` | The filters in front of address indexes (`llg_address_filter_t`): no live key is ever turned away and fewer than a quarter of absent keys pass, through growth of the wait-source row index (at most half full below `LLG_WAIT_SOURCES_DENSE` entries), the address index and the dependency binding index, removal of half of 20,000 rows (stale bits dropped once the set bits outnumber the rows by an eighth of the index; a row freed and created again for the same storage a thousand times never rebuilds the filter), re-insertion from the row pool, and teardown; the created-row count advances once per created row and at cleanup, never on a free or a lookup, and a pooled row names no key. An NBA shadow's kept row (`nba_shadow_row`) stays its target's through the row being freed and created again, is not taken for the target's once the pool hands it to another key, and is never read in the next lifetime. |
| `assertion_hot_probe.c` | 37 predicate and sequence concurrent assertions of mixed clocks, edges, kinds, `disable iff` and accept/reject controls: the hot-part array stays line-aligned in registration order and each record and hot part point at each other through every growth (8, 16, 32 entries); the hot fields hold the registered values; the asynchronous-abort list holds exactly the asynchronous controls in registration order; each clock signal's record lists exactly the assertions with that leading or extra clock, by ascending position, and a signal that clocks nothing has no record and marks no assertion; a posedge of each clock marks exactly the live, not disabled assertions with that leading or extra clock edge (a pending edge or a sequence clock event); a publication evaluates exactly the enabled asynchronous controls; cleanup empties the array and the list, and a second run starts afresh. Records sit on line boundaries with the fields an Observed visit of a predicate assertion reads in their first two lines; ended `|=>` attempts are reused newest first, and cleanup frees them and the record blocks. |
| `sampled_cells_probe.c` | Dense sampled cell images of three arrays (two packed, one real) registered out of address order: the lookup index is sorted and a second registration shares the image; an unpublished store before the first sample still reaches it (the first sample copies every cell); each written cell is listed once per sample, writes outside the images list nothing, the image keeps the slot's Preponed values until the next sample, which copies exactly the listed cells; a slot writing every cell twice lists each once; quiet packed and real stores are listed; cleanup empties the images and their write bounds. A 5000-cell descriptor array's sampled save table grows to 16,384 entries in a burst, halves after each run of 64 slots filled below an eighth, down to 16 entries, regrows in a second burst, and a slot filling an eighth restarts the count; every saved value is the cell's value before its change. |
| `scope_index_probe.c`, `callback_finish_probe.c` | Growth/tombstones/out-of-order releases, retained cells, finish during evaluators, shared per-field contexts and force/qualifier cleanup. |
| `frame_cells_probe.c` | Caller-owned packed/native registration, exact-pointer lookup/removal, nested mixed heap/frame scopes, retained heap NBA after lexical exit, cancellation, repeated reuse of a completed callee frame, zero-resume exit followed by runtime unwind, and fatal rejection of an escaped intrusive cell. |
| `event_array_probe.c` | Mixed declared directions, negative/out-of-range/X selectors and inert invalid waits. |
| `nextest_control_probe.c` | Native cancellation, staged outputs, lexical activation exits, inertial/strobe/force callbacks and repeated starts. |
| `generated_scopes_probe.c`, `generated_coroutine_probe.c` | Handwritten output shapes: lexical cells, retained NBA/clocking transfers, masks, recursion, yielding calls, finish/cancel and stop/resume/close. |
| `stackless_runtime_probe.c` | Deep polled/anchored/arena cancellation, CALL/READY scheduling boundaries, exact/deferred stop, final finish, budget exit kinds, semaphore/mailbox cancellation, and T28 arena/cache counters. |
| `native_ownership_probe.c` | Root string cleanup and independent copies; 15 input/callback modes repeated eight times, including scans/plusargs/containers and writer cancellation through stackless frames. |
| `native_boundaries_probe.c` | Ref scope/relocation/removal; nine mailbox/stream modes repeated eight times with reentrant delivery on resume, peek, hand-back of a killed woken receiver and returning termination. |
| `review_lifetimes_probe.c` | Native indexing, detached refs/tombstones/zero payloads and wide indices; stable real/shortreal mailbox targets, hand-back of a killed woken receiver and a pending delivery dropped at teardown. Defensive API effects are not legal read-only HDL callback claims. |
| `word_copy_probe.c` | Independent per-bit reference (one state byte per bit, converted once through `sv4_from_limbs`, so the reference never calls the per-bit runtime setters) for concat/repeat, shifts, stream, part/indexed selections and selection-plan read/slice/set at 1/7/63/64/65/127/128/129/1023/4096 bits; unaligned offsets, every limb boundary, X/Z, reversed/clipped ranges, aliased writes, raw-mask normalization and zero owners. |
| `packed_selection_probe.c`, `packed_selection_scheduler_probe.c` | Independent per-bit oracle for 7,056 two-step chains plus third refinement, aliasing/X/wide indices, limb endpoints, NBA masks and synchronous scanner targets; scheduler cases do not switch stacks. |
| `packed_formal_probe.c` | 4,096 private-input mutations without caller changes, immediate ref publication, two-state member conversion and neighboring-field preservation; sanitizer-safe. |
| `fixed_array_storage_probe.c` | 16M logical cells without untouched owners; repeated independent/two-state copies, stable addresses, NBA issue-time snapshots/cancellation, aligned stream ordering and zero teardown owners. |
| `fixed_array_reduction_probe.c` | Five folds, first-element X/Z seeding, signed/widened maps, nested values/declared indices and 65/129-bit owners; 200,000 separate eight-bit cells without flattening and exact cleanup. |
| `sequential_predicate_probe.c` | 64 truth/prefix combinations, 129-bit and real truth, packed/array merge differences; 10,000 ownership cycles, bounded peaks and zero skipped-clause allocations. |
| `memory_image_probe.c` | Eight exact-output modes at 1/7/8/65/129 bits, signedness, X/Z padding, numeric extension/truncation, a word with a digit more than its element holds ending the load (S27-D2), sparse files and equivalent signed address spellings; no stack switches. |
| `value_lifetime_benchmark.c` | Mixed-width clone/replace/add/resize/move with a 1,048,575-bit sentinel; exact per-cycle baseline, bounded peak, zero teardown, counts/checksum/CPU time. |

Retain capability-specific entries such as `packed_selection_map`, zero/storage/
value rejection modes, `packed_selection_nba`, `packed_selection_input`,
`packed_formal_owner_contracts`, both fixed-fold/predicate modes and memory_image.
Do not silently omit tests or count native cases as accepted HDL features.

Debug poisoning fills fresh root and embedded/arena callee payloads and dead
sibling overlays with `LLG_CO_POISON_BYTE` (`0xA5`); it does not itself trap an
arbitrary uninitialized payload read. `coroutine_poison_probe.c` reads those
bytes and checks that release macros preserve seeded storage and callee headers.
Generated overlay exits drain owners before poisoning; flattened parent storage
and retained heap owners remain live. Header liveness and dispatch checks catch the
explicit corruptions above. The standalone anchor-loop bad-state handler prints
the function/state; the scheduler's handler additionally prints an HDL backtrace.
Chunk counters count system allocations and cache hits, not value/wait allocations
or arena bump operations. Empty chain arenas can coexist with retained chunks in
the globally bounded cache. The scale probe deliberately fits that cache; a larger
simultaneously live dynamic-call working set can exceed it and allocate again.

## Measurement and integration boundaries

`tracked_value.c` instruments the full production value facade, including scratch
allocations. Coherent counters use a C11 atomic flag because the writer may free
values; check final totals after joining it. Counts exclude allocator metadata,
RSS, frontend memory and uninstrumented scheduler/container/native allocations.
Sanitizers cover exercised heap lifecycles separately. The benchmark's
`fixed_capacity_reference_bytes` is analytical, not a measured legacy simulator;
CPU/elapsed measurements do not establish whole-simulator speedups.

Original value/container/file-I/O isolation probes are shared with Cargo. Original
runtime/waveform sources are built directly, not replaced with smaller expectations.
Test-only temporary-owner adapters are drained at boundaries and never become
production allocation policy. Callback returns remain independent owners;
consuming formatters get fresh arguments. Iterate actual limb counts.

Actual Rust emitter tests render `ExecutionModel`, build C and exercise ownership
and repeated start/close; public HDL tests add frontend/lowering. Keep all layers:

```sh
cargo test --lib --no-default-features sim::emit_c::owned::tests
cargo test --lib --no-default-features structured_owned_model_
cargo test --locked --no-default-features --test sim_dynamic_ownership
```

The public publication/cancel/plateau cases retain independent optimizer-paired
oracles; migration rejection fails. See [repository validation](../readme.md#dynamic-ownership-validation)
and [feature status](../../docs/sim_features.md#status-markers).

## Independent arithmetic oracle and optional legacy comparison

Build the ctypes library without sanitizers:

```sh
cmake -S tests/runtime_value_storage -B target/storage-oracle -DLLG_STORAGE_TEST_ORACLE_LIBRARY=ON
cmake --build target/storage-oracle --target value_oracle --config Debug
python tests/runtime_value_storage/value_oracle.py --dynamic target/storage-oracle/libvalue_oracle.so
```

Use the actual dylib/dll/configuration path on other hosts. The script checks
35,000 results against Python integers and rejects Python optimization that disables
checks. Optional legacy comparison checks 84,600 values plus real/decimal conversion
and input nonmutation, using the stage-01 library, not the dynamic library:

```sh
cc -std=c11 -O2 -fPIC -shared -DLLG_MODEL_MAX_WIDTH=1024 /path/to/stage01/src/sim/rt/llg_value.c -lm -o /tmp/value-stage01.so
python tests/runtime_value_storage/value_oracle.py --dynamic target/storage-oracle/libvalue_oracle.so --legacy /tmp/value-stage01.so
```

This test-only representation is not production compatibility or the Rust/C parity
gate. Independent integer checks remain necessary when both implementations share
an old semantic error.

## Repeatable validation

```sh
python3 tests/runtime_value_storage/validate.py --compiler gcc --compiler clang --sanitizers
python3 -m unittest discover -s tests/runtime_value_storage -p test_validation_runner.py -v
python3 tests/runtime_value_storage/check_flat_runtime.py --compiler gcc --compiler clang
```

The runner needs Python 3.10+ and CMake/CTest. It defaults to native Debug/Release
C builds, creates new `target/p07/<run>/` reports/logs/capability manifests, and
requires explicit outputs to be new/empty. Reject missing/zero/duplicate/disabled
tests and stale products. Timeouts terminate POSIX groups or Windows process trees.

`--full` additionally requires Rust formatting/checking, structured emitter tests,
ABI/cache checks, both active emitted-C smoke/lifecycle tests, public HDL in both
optimizer modes and the all-feature repository suite. Missing native waveform/
scheduler/coroutine coverage blocks full-host acceptance; generated HDL is native,
not implicitly sanitized. Exit 0 means requested checks passed, 1 failed, 2 blocked.

`--without-waveforms`/`--without-scheduler` explicitly select component-only coverage.
Windows MSVC CI builds and runs a generated model, while macOS records actual
architecture-dependent coverage. Those configured lanes still require native-host
validation before they certify their platforms; Linux results do not substitute for it.
The flat checker verifies fragment order and strict facade C11 compilation, accepts
GCC/Clang and cl/clang-cl with optional `--without-scheduler`, requires the current
ABI to compile and the stale ABI to fail. Linux execution does not validate MSVC.

## Selected value backend

`LLG_STORAGE_TEST_VALUE_BACKEND=compact` builds every runtime, scheduler,
container, VPI and waveform probe above against the compact descriptor, as
generated models select it; `LLG_STORAGE_TEST_COMPACT_KERNELS=gmp` selects GMP
kernels, built from the bundled `vendor/gmp` subset with the recipe generated
models use (`gmp.cmake`, `src/sim/rt/gmp/llg_gmp.cmake`) unless `LLG_GMP_ROOT`
names an installation. The compact units are compiled once with
`malloc`/`calloc`/`realloc`/`free` renamed to the tracked hooks in
`tracked_value.c`/`storage_runtime.c`, so live-owner, byte and allocation
counters cover both backends. A resize of an existing owner (compact X/Z plane
growth or removal) changes the byte counters but is not counted as a new
allocation. Only the legacy plane-layout probe (`storage_probe.c`) is omitted;
the standalone compact probes below own the compact storage contract and cannot
be combined with this option.

Probes read and write values only through the neutral bridge (`probe_value.h`):
oracle plane words, per-bit states, owner independence by mutate-and-restore,
and the selected backend's exact payload bytes and owner allocation counts.
`allocation_failure_probe.c` injects an allocation failure into constructors,
wide clones, X/Z results and a queue element capture; each mode must end with
the fatal allocation report (`SIM-031`).

```sh
cmake -S tests/runtime_value_storage -B /build/llg-storage-compact -DCMAKE_BUILD_TYPE=Debug \
  -DLLG_STORAGE_TEST_VALUE_BACKEND=compact -DLLG_STORAGE_TEST_COMPACT_KERNELS=gmp
cmake --build /build/llg-storage-compact --parallel 6
ctest --test-dir /build/llg-storage-compact --output-on-failure --parallel 6
```

Add `-DLLG_STORAGE_TEST_SANITIZERS=ON -DCMAKE_C_FLAGS=-DLLG_CO_DEBUG=1` for the
sanitizer and coroutine-debug lane. `tests/runtime_value_storage.rs` runs the
legacy, compact portable and compact GMP projects (the last against
`LLG_TEST_GMP_ROOT` when set).

## Standalone compact value backend

The optional compact probes build `src/sim/rt/value_gmp/` separately from model
embedding. They link the live legacy backend for differential comparison and use
independent exhaustive <=4-bit state tables and Python integer vectors. Checks
include canonical B removal, exact payload bytes, ownership/aliasing, max width,
exclusive-limit rejection and allocation counts. Public headers remain GMP-free.

```sh
cmake -S tests/runtime_value_storage -B /build/llg-compact-gcc \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_C_COMPILER=gcc \
  -DLLG_STORAGE_TEST_WAVEFORMS=OFF -DLLG_STORAGE_TEST_COMPACT=ON
cmake --build /build/llg-compact-gcc --parallel 6 --target compact_checks
ctest --test-dir /build/llg-compact-gcc -R '^compact_' --output-on-failure --parallel 6
/build/llg-compact-gcc/compact_gmp_benchmark
```

The `compact_checks` target builds every enabled compact probe (S1–S9 and
V06 consumer bridges) for portable and GMP kernels (bundled GMP, or
`-DLLG_GMP_ROOT=/path/to/gmp-install`). Use a separate build directory with
`-DCMAKE_C_COMPILER=clang` for Clang, or add
`-DLLG_STORAGE_TEST_SANITIZERS=ON` for GCC ASan/UBSan. Allocation counter targets
use linker wrapping on ELF Unix hosts. Checks remain active under `NDEBUG`.
The Python harness communicates through standalone executables so a non-PIC
static GMP archive is sufficient. Each oracle executable returns copied logical
words, shape/sign and owned payload bytes, never a backend descriptor.

Benchmarks emit seven-sample medians and ranges for fresh results and initialized
destination reuse, including X/Z operands and 65-bit multiplication. Copy reuse
uses `sv4_copy`; arithmetic reuse uses the emitter's replace-of-fresh-result
pattern. These are indicative microbenchmarks, with no whole-model claim.

### Facade comparison client

`facade_compare_bridge.c` is a client of `llg_value.h` only, the interface a
generated model compiles against. CMake builds the same file three times: against
the legacy library (`facade_compare_legacy`), and with `LLG_SV4_USE_GMP=1` against the
portable and the GMP compact library, plus `facade_compare_selected.c`, which compiles
`value/destinations.c` the way the model's `llg_value.c` does. Each executable runs
fixed deterministic inputs (widths 1, 63, 64, 65 and 128 including mixed pairs, both
signs, zero, all ones, all X, all Z, sign bit only, random known, random X/Z and
alternating patterns) through every operation and prints the results, including the
destination forms into empty, live and aliased destinations. `facade_compare.py`
requires every line of the compact output to equal legacy's; only the value ABI
number (4 and 5) differs by design. A line starts with the operation it exercises,
and the runner requires an output line for every operation that
[`facade_comparisons.tsv`](facade_comparisons.tsv) assigns to `facade_compare_${mode}`.
`sv4_bytes` (payload accounting differs by design, formula-checked in
`compact_probe.c`) and `llg_value_require_abi` (a link guard, covered by the wrong-backend
archive test in `sim_value_backends`) are the two operations not compared line by line.

```sh
cmake -S tests/runtime_value_storage -B /build/llg-compact-gcc -DLLG_STORAGE_TEST_COMPACT=ON \
  -DLLG_STORAGE_TEST_WAVEFORMS=OFF -DLLG_STORAGE_TEST_SCHEDULER=OFF
cmake --build /build/llg-compact-gcc --parallel 6 --target facade_compare_all
ctest --test-dir /build/llg-compact-gcc -R '^facade_compare_' --output-on-failure
```

### Compact selections and assembly (V05 S4/S5)

`compact_selection.cmake` adds isolated targets for captured selection plans,
reference reads, concatenation, replication, streams and array conditional merge.
The probe exhausts all <=4-bit source state patterns, all four-state pairs of
4-bit array payloads, small signed/unsigned bases, and <=3-bit concatenation
pairs. Independent per-position/element oracles accompany live legacy comparison
over the G1 width list through the exclusive limit minus one. Tests include
intermediate clipping, invalid prefixes, reversed ranges, empty intervals,
overlapping writes, independent owners surviving source mutation/destruction,
X/Z/default element semantics and unsigned result shape. Native source graphs
cover every reference kind and both queue callback routes.

Use the preceding compact configure command, then:

```sh
cmake --build /build/llg-compact-gcc --parallel 6 --target \
  compact_portable_selection_probe compact_gmp_selection_probe \
  compact_portable_selection_allocations compact_gmp_selection_allocations \
  compact_portable_selection_facade compact_gmp_selection_facade \
  compact_portable_selection_benchmark compact_gmp_selection_benchmark
ctest --test-dir /build/llg-compact-gcc \
  -R '^compact_(portable|gmp)_(selections|selection_)' --output-on-failure --parallel 6
/build/llg-compact-gcc/compact_portable_selection_benchmark
/build/llg-compact-gcc/compact_gmp_selection_benchmark
```

Rejection tests exercise overflow/limit sizes, zero streaming slice, invalid plan
shapes/storage/source widths and invalid array shape. ELF allocation counters
check no B promotion for known selected subranges of unknown sources, one
promotion on X/Z writes, automatic B removal and allocation-free small paths.
The standalone public-name probe exercises reference/selection aliases.
Word-boundary probes sweep reversed reads and aliased writes at every bit
alignment, streaming slices 1 through 130, and empty-source/destination writes.
Benchmarks report seven-sample medians/ranges at 1, 64, 65, 256 and 4096 bits,
known and X/Z, with fresh results; write rows include cloning the fresh target.
These remain component measurements, without generated-model or HDL claims.

The S6–S9 adapter probes add exhaustive two-driver strength endpoints, all UDP
mask/state combinations, enum order/defaults, full/unaligned-range resolution,
real/time conversion and failure cases, bounded radix/decimal formatting, exact
host indices, checked widths and source-compatible macro/reference types.
`compact_adapters_oracle.py` checks numeric/text results against Python integers,
rational rounding and struct bit conversions in both backends. Large finite
packed-to-real results permit at most one double ULP; exact bit reinterpretation
and real-to-integer conversion have exact expectations.

Build the additional targets in either configured compact build directory:

```sh
cmake --build /build/llg-compact-gcc --parallel 6 --target \
  compact_portable_net_adapters compact_gmp_net_adapters \
  compact_portable_real_time compact_gmp_real_time \
  compact_portable_format_index compact_gmp_format_index \
  compact_portable_facade_adapters compact_gmp_facade_adapters \
  compact_legacy_facade_adapters compact_adapters_oracle_legacy \
  compact_adapters_oracle_portable compact_adapters_oracle_gmp \
  compact_portable_adapters_benchmark compact_gmp_adapters_benchmark
ctest --test-dir /build/llg-compact-gcc -R '^compact_' --output-on-failure --parallel 6
/build/llg-compact-gcc/compact_gmp_adapters_benchmark
```

The adapter benchmark measures seven alternating-order samples at 1/64/65/256/
4096 bits, known and X/Z, including fresh owned results and scalar/text inspection.
Bit reinterpretation and rtoi have their fixed 64/32-bit result widths; real delay
is a native scalar. Packed delay uses a representable low-limb input.
Checked-width timing uses valid
known inputs; its X/Z rejection is exercised by the failure probes. No model
selection, scheduler adoption or native non-Linux qualification is implied.

`selected_legacy_facade`, `selected_portable_facade` and `selected_gmp_facade` use
`llg_value.h` with compile-time selection to exercise the shared word/text/VPI32
bridge and the selected descriptor size. They supplement the standalone prefixed
backend probes. Generated-source and archive selection are checked separately by
`sim_value_backends`, including positive generated-HDL parity.


The S2/S3 family probes are enabled by the same compact option. Build their
separate targets before selecting all compact CTests:

```sh
cmake --build /build/llg-compact-gcc --parallel 6 --target compact_v05a_checks
ctest --test-dir /build/llg-compact-gcc -R '^compact_.*families_' \
  --output-on-failure --parallel 6
/build/llg-compact-gcc/compact_portable_families_benchmark
```

The family harness exhausts four-state binary inputs of every width through four,
including unequal widths and all signs, and every same-width range triple through
four with all eight sign combinations. Wide checks cover the G1 width list and
maximum admitted width, count limb boundaries, high/unknown count words,
result independence, destination-as-operand replacement and canonical payloads.
Python supplies separate integer/state vectors for every family operation.
The counter probe checks allocation-free small operations and wide predicates,
independent zero-count shifts and B removal when all unknown bits shift out.
Family benchmarks emit seven-sample fresh-result medians/ranges for all 20 call
variants, including both onehot modes, known and X/Z at 1..4096 bits. Their
comparison operands are independent equal values so case scans execute fully.

### Compact V06 consumer bridges (V05d)

`compact_consumers.cmake` adds small exhaustive and wide differential probes, a
public-name client and ELF allocation counters for each kernel configuration.
Masks/payloads exhaust all four-state pairs through three bits; ranges and digit
appends exhaust four-state payloads through four, and known modular arithmetic
exhausts eight-bit payloads with small factors/addends. Independent per-position
and binary arithmetic oracles check ordering, clipping and modulo-width carries.
Wide cases include every G1 width through 1048575, all word alignments of the
logical-plane slice loader, UINT32_MAX clipping, source/destination/mask aliases,
unaligned VPI32 records with stride 8/9/13, odd/partial imports, padding and copied
A/B snapshots, and exact `01xz` text with zero extension and output sentinels.
Known/read paths use no scratch allocation; X/Z writes require at most one B
promotion, and removing the last unknown requires one shrink. This describes
compact allocation behavior; legacy always retains three allocated planes.

Build `compact_checks` using the compact configure command above. For a focused
run use `ctest --test-dir /build/llg-compact-gcc -R '^compact_.*consumers_'
--output-on-failure --parallel 6`. Generated selection and HDL parity are covered by `sim_value_backends`.

### Compact arithmetic destinations (V05d)

`compact_destinations.cmake` is included in `compact_checks`. The probes exhaust
four-state operands through four bits, every width/sign combination, empty and
initialized destinations, and left/right/both operand aliases. Independent small
integer/state expectations and live legacy comparisons check all three operations.
Wide checks include 64/65-bit transitions, partial limbs, full-product threshold
boundaries, maximum-width add/sub and unknown multiplication, independent owner
lifetimes and canonical B removal. ELF counters verify storage reuse, no
allocations for equal-width known add/sub, alias multiplication allocation, and
required B promotion/removal. Public aliases compile in a standalone client.

After the compact configure/build commands above, focused checks and benchmarks
use the assigned concurrency budget (four threads in this example):

```sh
ctest --test-dir /build/llg-compact-gcc -R '^compact_.*destinations_' \
  --output-on-failure --parallel 4
/build/llg-compact-gcc/compact_portable_destinations_benchmark
/build/llg-compact-gcc/compact_gmp_destinations_benchmark
```

The benchmark reports seven alternating-order sample medians/ranges for add/sub/
mul destinations at 1/64/65/256/4096 bits, with known, X and Z inputs, independent
destinations and left/right/both aliases. Operands/destinations are initialized
outside timing; aliased results feed subsequent iterations. Wide X/Z alias rows
become all-X after the first iteration. Payload bytes describe input storage;
there is no generated-model performance claim.
