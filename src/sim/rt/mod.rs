//! rt — the C11 simulation runtime embedded as strings.
//!
//! Each `*_sources` accessor returns one group of the runtime's C files, for
//! example [`value_sources`] (`llg_value.h`, `llg_value.c`) and
//! [`runtime_sources`] (the scheduler `llg_rt.h`, `llg_rt.c`);
//! [`gmp::bundled_gmp_sources`] and [`selftest_source`] are the bundled GMP
//! subset and the self test. The driver writes them into a build directory and
//! builds them with the generated model through CMake (`sim::build`). The
//! runtime is deliberately not linked into the Rust binaries. Its 4-state math
//! mirrors `core::elab`.
//!
//! The accessors are `#[inline(never)]`: an optimized build would otherwise
//! copy them, with their text, into each codegen unit that calls one.

pub mod gmp;

/// The bounded public VPI declarations and generated-model bridge.
/// The dynamic-object layer (`llg_vpi_dynamic.c`), the runtime-structure
/// layer (`llg_vpi_runtime.c`) and the action-callback layer
/// (`llg_vpi_services.c`) follow `llg_vpi.c` in the same translation unit,
/// whose private helpers they use. The DPI-C bridge and `svdpi.h` routines (`llg_dpi.c`) follow the VPI
/// bridge in the same translation unit, which every model links, so user
/// libraries always resolve them.
#[inline(never)]
pub fn vpi_sources() -> (&'static str, &'static str) {
    (
        include_str!("vpi_user.h"),
        concat!(
            include_str!("llg_vpi.c"),
            include_str!("llg_vpi_dynamic.c"),
            include_str!("llg_vpi_runtime.c"),
            include_str!("llg_vpi_services.c"),
            include_str!("llg_dpi.c")
        ),
    )
}

/// The `sv_vpi_user.h` written beside every generated model: the assertion
/// and coverage constants of IEEE 1800-2009 Annex M that the VPI bridge
/// supports. It includes `vpi_user.h`.
#[inline(never)]
pub fn sv_vpi_header() -> &'static str {
    include_str!("sv_vpi_user.h")
}

/// The `svdpi.h` (IEEE 1800-2009 Annex I) written beside every generated
/// model, for the model and for DPI-C libraries compiled against it. It
/// defines the fixed-width types through `<inttypes.h>` on every host (I.2).
#[inline(never)]
pub fn svdpi_header() -> &'static str {
    include_str!("svdpi.h")
}

/// Internal bridge header included by generated models: the DPI-C bridge
/// declarations (`llg_dpi.h`), then the VPI bridge, which includes them.  The public plugin
/// header is emitted as `vpi_user.h`; keeping this header separate avoids
/// exposing model metadata structures to applications.
#[inline(never)]
pub fn vpi_bridge_header() -> &'static str {
    concat!(include_str!("llg_dpi.h"), include_str!("llg_vpi.h"))
}

/// Foreign call contexts for DPI-C chains whose exported tasks consume time
/// (ADV-018, `foreign_contexts/readme.md`), written as `llg_dpi_context.c`.
/// Its declarations are in the bridge header (`llg_dpi.h`). It is a
/// translation unit of its own in the runtime archive, so only models whose
/// suspendable import shims reference it link it and the thread library.
#[inline(never)]
pub fn foreign_context_source() -> &'static str {
    include_str!("foreign_contexts/llg_dpi_context.c")
}

/// Scheduler-independent deterministic random-stream service.  It owns the
/// PCG stream, hierarchy derivation, unbiased ranges, and state serialization.
#[inline(never)]
pub fn rng_sources() -> (&'static str, &'static str) {
    (include_str!("llg_rng.h"), include_str!("llg_rng.c"))
}

/// (header, implementation) of the constraint solver behind `randomize()`
/// (IEEE 1800-2009 clause 18). The solver depends on no other runtime
/// module: values cross its interface as 2-state words and random draws come
/// through a callback, so it builds standalone for the runtime probes.
#[inline(never)]
pub fn constraint_sources() -> (&'static str, &'static str) {
    (
        include_str!("llg_constraint.h"),
        concat!(
            include_str!("constraints/common.c"),
            include_str!("constraints/eval.c"),
            include_str!("constraints/aig.c"),
            include_str!("constraints/bdd.c"),
            include_str!("constraints/sample.c"),
            include_str!("constraints/cdcl.c"),
            include_str!("constraints/solve.c"),
            include_str!("constraints/expand.c"),
        ),
    )
}

/// Stackless coroutine frame, chain, anchor, and arena support.
#[inline(never)]
pub fn coroutine_sources() -> (&'static str, &'static str) {
    (include_str!("llg_co.h"), include_str!("llg_co.c"))
}

/// (header, implementation) of the event scheduler and runtime facade.
/// Compile together with [`value_sources`] and [`coroutine_sources`].
#[inline(never)]
pub fn runtime_sources() -> (&'static str, &'static str) {
    (
        include_str!("llg_rt.h"),
        concat!(
            include_str!("llg_rt_prelude.c"),
            include_str!("scheduler/storage.c"),
            include_str!("scheduler/state.c"),
            include_str!("scheduler/policy.c"),
            include_str!("gc/collector.c"),
            include_str!("scheduler/output_files.c"),
            include_str!("scheduler/process_registry.c"),
            include_str!("scheduler/randomize.c"),
            include_str!("scheduler/activations.c"),
            include_str!("scheduler/value_scopes.c"),
            include_str!("scheduler/wait_queues.c"),
            include_str!("scheduler/deferred_assertions.c"),
            include_str!("scheduler/wakeup.c"),
            include_str!("scheduler/mailboxes.c"),
            include_str!("scheduler/named_events.c"),
            include_str!("scheduler/process_control.c"),
            include_str!("scheduler/forks.c"),
            include_str!("scheduler/dependencies.c"),
            include_str!("scheduler/force.c"),
            include_str!("gc/roots.c"),
            include_str!("scheduler/lifecycle.c"),
            include_str!("scheduler/plusargs.c"),
            include_str!("scheduler/simulation_control.c"),
            include_str!("scheduler/registration.c"),
            include_str!("scheduler/sampling.c"),
            include_str!("scheduler/time.c"),
            include_str!("scheduler/process_waits.c"),
            include_str!("scheduler/domains.c"),
            include_str!("scheduler/event_waits.c"),
            include_str!("scheduler/nonblocking.c"),
            include_str!("scheduler/bound_updates.c"),
            include_str!("scheduler/fixed_arrays.c"),
            include_str!("scheduler/stochastic.c"),
            include_str!("scheduler/reference_writes.c"),
            include_str!("scheduler/nets.c"),
            include_str!("scheduler/switches.c"),
            include_str!("scheduler/timing_checks.c"),
            include_str!("scheduler/sdf.c"),
            include_str!("scheduler/nba_commit.c"),
            include_str!("scheduler/formatting.c"),
            include_str!("scheduler/patterns.c"),
            include_str!("scheduler/file_io.c"),
            include_str!("scheduler/scanning.c"),
            include_str!("scheduler/memory_io.c"),
            include_str!("scheduler/assertion_control.c"),
            include_str!("scheduler/sequences.c"),
            include_str!("scheduler/concurrent_assertions.c"),
            include_str!("scheduler/properties.c"),
            include_str!("scheduler/future_assertions.c"),
            include_str!("scheduler/free_variables.c"),
            include_str!("scheduler/monitors.c"),
            include_str!("scheduler/combinational.c"),
            include_str!("scheduler/scheduler.c"),
            include_str!("scheduler/vpi_support.c"),
            include_str!("scheduler/output.c"),
            include_str!("scheduler/destinations.c"),
            include_str!("coverage/coverage.c"),
            include_str!("coverage/database.c"),
            include_str!("coverage/assertions.c"),
            include_str!("coverage/fsm.c"),
            include_str!("coverage/code.c"),
        ),
    )
}

/// (header, implementation) of scheduler-independent value operations and casts.
/// Write the legacy [`value_backend_sources`], the [`message_headers`] and the
/// `llg_compiler.h` of [`platform_headers`] beside these files. This C11 module
/// can be compiled independently, linking only the math library.
#[inline(never)]
pub fn value_sources() -> (&'static str, &'static str) {
    value_sources_for(super::value_backend::ValueBackend::Legacy)
}

/// Selected facade and implementation. Compact units remain separate so only
/// kernels.c includes GMP, and private implementation names cannot collide.
/// Write [`value_backend_sources`], the [`message_headers`] and the
/// `llg_compiler.h` of [`platform_headers`] beside these files and compile all
/// units with the same backend and kernel selectors.
#[inline(never)]
pub fn value_sources_for(
    backend: super::value_backend::ValueBackend,
) -> (&'static str, &'static str) {
    let source = match backend {
        super::value_backend::ValueBackend::Legacy => concat!(
            include_str!("llg_value_prelude.c"),
            include_str!("value/storage.c"),
            include_str!("value/operations.c"),
            include_str!("value/array_conditional.c"),
            include_str!("value/selection_plan.c"),
            include_str!("value/udp.c"),
            include_str!("value/references.c"),
            include_str!("value/destinations.c"),
        ),
        super::value_backend::ValueBackend::Compact => concat!(
            "#include \"llg_value.h\"\n",
            include_str!("value/destinations.c"),
        ),
    };
    (include_str!("llg_value.h"), source)
}

/// Selected header dependencies and compact implementation units in build order.
#[inline(never)]
pub fn value_backend_sources(
    backend: super::value_backend::ValueBackend,
) -> &'static [(&'static str, &'static str)] {
    match backend {
        super::value_backend::ValueBackend::Legacy => &[
            ("value/backend.h", include_str!("value/backend.h")),
            (
                "value/consumer_bridge.h",
                include_str!("value/consumer_bridge.h"),
            ),
            ("value/bridge.h", include_str!("value/bridge.h")),
            ("value/destinations.h", include_str!("value/destinations.h")),
            ("value/words.h", include_str!("value/words.h")),
            ("value/class.h", include_str!("value/class.h")),
            ("value/narrow.h", include_str!("value/narrow.h")),
        ],
        super::value_backend::ValueBackend::Compact => &[
            ("value/bridge.h", include_str!("value/bridge.h")),
            ("value/destinations.h", include_str!("value/destinations.h")),
            ("value/words.h", include_str!("value/words.h")),
            ("value/class.h", include_str!("value/class.h")),
            ("value/narrow.h", include_str!("value/narrow.h")),
            ("value_gmp/backend.h", include_str!("value_gmp/backend.h")),
            (
                "value_gmp/reference_types.h",
                include_str!("value_gmp/reference_types.h"),
            ),
            (
                "value_gmp/selection_inline.h",
                include_str!("value_gmp/selection_inline.h"),
            ),
            (
                "value_gmp/consumer_inline.h",
                include_str!("value_gmp/consumer_inline.h"),
            ),
            ("value_gmp/internal.h", include_str!("value_gmp/internal.h")),
            ("value_gmp/ranges.h", include_str!("value_gmp/ranges.h")),
            ("value_gmp/storage.c", include_str!("value_gmp/storage.c")),
            ("value_gmp/logic.c", include_str!("value_gmp/logic.c")),
            (
                "value_gmp/arithmetic.c",
                include_str!("value_gmp/arithmetic.c"),
            ),
            (
                "value_gmp/shifts_reductions.c",
                include_str!("value_gmp/shifts_reductions.c"),
            ),
            (
                "value_gmp/comparison_membership.c",
                include_str!("value_gmp/comparison_membership.c"),
            ),
            (
                "value_gmp/selections.c",
                include_str!("value_gmp/selections.c"),
            ),
            (
                "value_gmp/references.c",
                include_str!("value_gmp/references.c"),
            ),
            ("value_gmp/assembly.c", include_str!("value_gmp/assembly.c")),
            (
                "value_gmp/consumer_bridge.c",
                include_str!("value_gmp/consumer_bridge.c"),
            ),
            ("value_gmp/kernels.c", include_str!("value_gmp/kernels.c")),
            (
                "value_gmp/net_adapters.c",
                include_str!("value_gmp/net_adapters.c"),
            ),
            (
                "value_gmp/real_time.c",
                include_str!("value_gmp/real_time.c"),
            ),
            (
                "value_gmp/format_index.c",
                include_str!("value_gmp/format_index.c"),
            ),
        ],
    }
}

/// The platform layer: `llg_compiler.h` (compiler attributes, safe for
/// generated models) and the runtime-private `llg_platform.h` /
/// `llg_platform_native.h`, which own every operating-system conditional.
#[inline(never)]
pub fn platform_headers() -> &'static [(&'static str, &'static str)] {
    &[
        ("llg_compiler.h", include_str!("llg_compiler.h")),
        ("llg_platform.h", include_str!("llg_platform.h")),
        (
            "llg_platform_native.h",
            include_str!("llg_platform_native.h"),
        ),
    ]
}

/// The runtime message reporter (`llg_msg.h`) and the two tables it reads:
/// the layout shared with the host renderer (`core::report`) and the runtime
/// message ids. Written beside every model and every standalone runtime unit.
/// `llg_alloc_fault.h` is the allocation fault injection that `llg_msg.h`
/// includes in a test build with `LLG_ALLOC_FAULT` and in no other.
#[inline(never)]
pub fn message_headers() -> &'static [(&'static str, &'static str)] {
    &[
        ("llg_msg.h", include_str!("llg_msg.h")),
        ("llg_alloc_fault.h", include_str!("llg_alloc_fault.h")),
        ("llg_msg_layout.def", include_str!("llg_msg_layout.def")),
        ("llg_msg_ids.def", include_str!("llg_msg_ids.def")),
    ]
}

/// Scheduler-independent legacy `$random` and `$dist_*` implementations.
/// Compile together with generated models or as a standalone C11 module.
#[inline(never)]
pub fn random_sources() -> (&'static str, &'static str) {
    (include_str!("llg_random.h"), include_str!("llg_random.c"))
}

/// Scheduler-independent dynamic-array, queue, and associative-array storage.
#[inline(never)]
pub fn container_sources() -> (&'static str, &'static str) {
    (
        include_str!("llg_container.h"),
        concat!(
            include_str!("llg_container_prelude.c"),
            include_str!("container/value_descriptors.c"),
            include_str!("container/value_cells.c"),
            include_str!("container/dynamic_values.c"),
            include_str!("container/nested_sequences.c"),
            include_str!("container/queue_values.c"),
            include_str!("container/queue_value_mutations.c"),
            include_str!("container/dynamic_arrays.c"),
            include_str!("container/queues.c"),
            include_str!("container/methods.c"),
            include_str!("container/queue_references.c"),
            include_str!("container/assoc_tree.c"),
            include_str!("container/associative_arrays.c"),
            include_str!("container/element_references.c"),
            include_str!("container/associative_values.c"),
            include_str!("container/associative_value_queries.c"),
            include_str!("container/nested_associative.c"),
            include_str!("container/value_elements.c"),
            include_str!("container/native_references.c"),
            include_str!("container/destinations.c"),
            include_str!("container/method_gather.c"),
            include_str!("container/membership.c"),
            include_str!("container/bitstreams.c"),
        ),
    )
}

/// Scheduler-independent owned SystemVerilog string values and operations.
#[inline(never)]
pub fn string_sources() -> (&'static str, &'static str) {
    (include_str!("llg_string.h"), include_str!("llg_string.c"))
}

/// zlib v1.3.2 files from the `vendor/zlib` submodule that libfst needs
/// (deflate/inflate, `compress2`/`uncompress` and the `gz*` stream API). They
/// are written under `zlib/` and compiled into the waveform runtime with
/// `Z_PREFIX`, so generated models need no system zlib and cannot clash with
/// one linked by user DPI libraries.
macro_rules! zlib_source {
    ($name:literal) => {
        (
            concat!("zlib/", $name),
            include_str!(concat!("../../../vendor/zlib/", $name)),
        )
    };
}

/// libfst files from `vendor/libfst`, which the build script has patched in
/// place with `patches/libfst` (the repository holds the pristine snapshot).
macro_rules! libfst_source {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("../../../vendor/libfst/", $name)),
        )
    };
}

/// Optional waveform runtime, the official GTKWave libfst writer snapshot and
/// the bundled zlib it uses. These are written and compiled only for models
/// containing `#define LLG_WAVEFORM 1`.
#[inline(never)]
pub fn waveform_sources() -> &'static [(&'static str, &'static str)] {
    &[
        ("llg_wave.h", include_str!("llg_wave.h")),
        ("llg_wave.c", include_str!("llg_wave.c")),
        libfst_source!("fstapi.c"),
        libfst_source!("fstapi.h"),
        libfst_source!("fastlz.c"),
        libfst_source!("fastlz.h"),
        libfst_source!("lz4.c"),
        libfst_source!("lz4.h"),
        libfst_source!("fst_config.h"),
        libfst_source!("fst_win_unistd.h"),
        libfst_source!("wavealloca.h"),
        zlib_source!("zlib.h"),
        zlib_source!("zconf.h"),
        zlib_source!("zutil.h"),
        zlib_source!("zutil.c"),
        zlib_source!("adler32.c"),
        zlib_source!("crc32.h"),
        zlib_source!("crc32.c"),
        zlib_source!("deflate.h"),
        zlib_source!("deflate.c"),
        zlib_source!("trees.h"),
        zlib_source!("trees.c"),
        zlib_source!("inflate.h"),
        zlib_source!("inflate.c"),
        zlib_source!("inffast.h"),
        zlib_source!("inffast.c"),
        zlib_source!("inffixed.h"),
        zlib_source!("inftrees.h"),
        zlib_source!("inftrees.c"),
        zlib_source!("compress.c"),
        zlib_source!("uncompr.c"),
        zlib_source!("gzguts.h"),
        zlib_source!("gzlib.c"),
        zlib_source!("gzclose.c"),
        zlib_source!("gzread.c"),
        zlib_source!("gzwrite.c"),
    ]
}

/// Write optional waveform sources into a generated model directory.
pub(crate) fn write_waveform_sources(
    out_dir: &std::path::Path,
    writer: &mut super::SourceWriter,
) -> Result<(), super::build::BuildError> {
    write_source_files(out_dir, waveform_sources(), writer)
}

/// Write [`gmp::bundled_gmp_sources`] under `out_dir/gmp`.
pub(crate) fn write_bundled_gmp_sources(
    out_dir: &std::path::Path,
    writer: &mut super::SourceWriter,
) -> Result<(), super::build::BuildError> {
    write_source_files(out_dir, gmp::bundled_gmp_sources(), writer)
}

/// Write (relative path, contents) pairs, creating parent directories.
fn write_source_files(
    out_dir: &std::path::Path,
    files: &[(&str, &str)],
    writer: &mut super::SourceWriter,
) -> Result<(), super::build::BuildError> {
    for (name, content) in files {
        writer.write(&out_dir.join(name), content)?;
    }
    Ok(())
}

/// `value/class.h`, the C side of the value classes
/// (`emit_c::owned::value_class`).
pub fn value_class_header() -> &'static str {
    include_str!("value/class.h")
}

/// C fixture: sv4 value vectors (mirroring `core::elab` unit tests) plus scheduler checks (delay
/// ordering, NBA visibility, ping-pong).
#[inline(never)]
pub fn selftest_source() -> &'static str {
    include_str!("llg_rt_selftest.c")
}

/// Explicit-frame helper included by [`selftest_source`].
#[inline(never)]
pub fn selftest_support_source() -> &'static str {
    include_str!("selftest_co.h")
}

/// Fenced pre-migration waveform fixture; active tests are in runtime_value_storage.
#[inline(never)]
pub fn waveform_selftest_source() -> &'static str {
    include_str!("llg_wave_selftest.c")
}

#[cfg(test)]
mod tests;
