//! Whole-model assembly, storage declarations, processes, and initialization.

use super::constants::{
    c_string_literal, emit_const, emit_const_for_real, emit_const_for_vector, round_shortreal,
};
use super::context::RCtx;
use super::expressions::{coerce_two_state, packed_default};
use super::names::{
    bound_identifiers, identifiers_anywhere, rewrite_identifiers, rewrite_names,
    BoundedIdentifiers, NameFilter,
};
use super::statements::{render_stmt_impl as render_stmt, wait_any_text_in_region};
use super::EmitError;
use crate::sim::execution::{
    CallMechanism, CoroutineId, ExecutionAnalysis, ExecutionModel, ExecutionProcess,
    ExecutionTerminator, ScheduleRegion, SuspensionOperation, TriggerPlan,
};
use crate::sim::ir::{
    IrConcurrentAssertionKind, IrFunc, IrModel, IrProcessKind, IrSequence, IrType, IrVpiObjectKind,
    VirtualDispatch,
};
use crate::sim::located::{locate_at, locate_at_origin};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

mod interfaces;
pub(in crate::sim::emit_c) use interfaces::template_storage_name;
use interfaces::{
    function_return_type, render_virtual_interface_call_bodies,
    render_virtual_interface_call_prototypes, render_virtual_interface_runtime,
    render_virtual_interface_storage_type,
};
mod classes;
use classes::{
    render_class_decls, render_virtual_dispatch_bodies, render_virtual_dispatch_prototypes,
};
mod assertions;
use assertions::{assertion_predicate_name, assertion_sequence_name};
pub(super) mod storage;
use storage::{event_array_tables, render_signal_decls, render_static_local_decls};
pub(in crate::sim::emit_c) use storage::{
    nba_element_shadow_tables, nba_shadow_name, nba_shadow_storage, path_source_storage,
};
pub(in crate::sim::emit_c) mod vpi;
use vpi::{render_vpi_builtin_calls, render_vpi_compile_calls, render_vpi_metadata};
mod functions;
pub(super) use functions::caller_capture_param;
pub(super) use functions::handle_marker_param;
pub(super) use functions::native_companion_param;
pub(super) use functions::rand_feed_temps;
use functions::{block_stmts_of, func_params, func_prototype, packed_result};
use functions::{RAND_FEED_COVER, RAND_FEED_SITE_ARGUMENT};
mod dpi;
mod dpi_exports;
use dpi::{dpi_external_prototype, dpi_helpers, internal_return_type, render_dpi_thunk};
use dpi_exports::{render_dpi_declarations, render_dpi_export_bodies};
mod processes;
use processes::process_runtime_name;
mod initialization;
mod net_batches;
mod recursion;
pub(super) mod sharing;

/// The recursion depth guard shared by emitted functions and DPI thunks.
const LLG_MAX_FUNC_DEPTH: u32 = 256;

pub(super) fn owned_func_params(function: &IrFunc) -> String {
    func_params(function)
}
pub(super) fn owned_func_param_fields(function: &IrFunc) -> Vec<(String, String)> {
    functions::func_param_fields(function)
}
/// Coroutine argument fields; see `functions::frame_param_fields`.
pub(super) fn owned_frame_param_fields(function: &IrFunc) -> Vec<(String, String)> {
    functions::frame_param_fields(function)
}
/// C return type of a non-coroutine function (`void` for packed results).
pub(super) fn owned_function_return_type(function: &IrFunc) -> &'static str {
    function_return_type(function)
}
/// The `_llg_result` frame field of a recursive subprogram's coroutine: a
/// pointer to the caller's initialized result storage, or `None` for void.
pub(super) fn recursive_result_field(function: &IrFunc) -> Option<(String, String)> {
    let ty = if function.ret_string {
        "llg_string_t*"
    } else if function.ret_chandle {
        "void**"
    } else {
        match function.ret {
            Some(IrType::Real { .. }) => "double*",
            Some(_) => "sv4_t*",
            None => return None,
        }
    };
    Some((ty.to_owned(), "_llg_result".to_owned()))
}
/// The site a subroutine-level null-handle check reports at
/// (`llg_class_require`): `what`, then the framed site the runtime reports
/// (`llg_rt_failed_access`): the subroutine's name and its declaration.
/// Callers check their receivers at the use (codegen's `required_site`), so
/// these checks of a method entry or a virtual dispatcher only report a
/// receiver that no use checked; the declaration is the position the
/// emitter knows. A synthetic origin keeps the plain label.
pub(super) fn subroutine_null_site(function: &IrFunc, what: &str) -> String {
    match function.origin() {
        origin @ crate::sim::semantic::Origin::Source { .. } => format!(
            "{what}\u{1f}{}\u{1f}{}",
            function.diagnostic_name(),
            origin.location()
        ),
        crate::sim::semantic::Origin::Synthetic { .. } => what.to_owned(),
    }
}
pub(super) fn owned_packed_result(function: &IrFunc) -> bool {
    functions::packed_result(function)
}
pub(super) fn owned_dpi_thunk(model: &IrModel, function: &IrFunc) -> Result<String, String> {
    render_dpi_thunk(model, function)
}
pub(super) fn owned_dpi_context_shim(
    model: &IrModel,
    function: &IrFunc,
    resume: u32,
    dispatch: &str,
) -> Result<String, String> {
    dpi::render_dpi_context_shim(model, function, resume, dispatch)
}

// ── Model rendering ───────────────────────────────────────────────────────────

/// Render the complete `model.c` for a lowered (and optimized) IR model:
/// the header comment the driver parses, signal/net/array storage, function
/// prototypes and bodies, process functions, and `main()`.
pub fn render(execution: &ExecutionModel) -> Result<String, EmitError> {
    Ok(render_with_symbols(execution)?.source)
}

pub(crate) fn render_with_symbols(
    execution: &ExecutionModel,
) -> Result<BoundedIdentifiers, EmitError> {
    render_cow(
        Cow::Borrowed(execution),
        crate::sim::value_backend::ValueConfig::default(),
    )
}

/// Render a model that the caller no longer needs. Each process's typed
/// operations are released as soon as its body is rendered, and a changed
/// arena-callee set is reanalyzed in place instead of on a copy.
pub(crate) fn render_with_value_config(
    execution: ExecutionModel,
    config: crate::sim::value_backend::ValueConfig,
) -> Result<BoundedIdentifiers, EmitError> {
    render_cow(Cow::Owned(execution), config)
}

fn render_cow(
    execution: Cow<'_, ExecutionModel>,
    config: crate::sim::value_backend::ValueConfig,
) -> Result<BoundedIdentifiers, EmitError> {
    config.validate().map_err(EmitError::new)?;
    render_bounded(
        execution,
        sharing::threshold().map_err(EmitError::new)?,
        config,
    )
}

#[cfg(test)]
pub(in crate::sim::emit_c) fn render_with_sharing_threshold(
    execution: &ExecutionModel,
    threshold: usize,
) -> Result<String, EmitError> {
    Ok(render_bounded(
        Cow::Borrowed(execution),
        threshold,
        crate::sim::value_backend::ValueConfig::default(),
    )?
    .source)
}

#[cfg(test)]
thread_local! {
    pub(in crate::sim::emit_c) static PREPARE_MODEL_CLONES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn render_bounded(
    execution: Cow<'_, ExecutionModel>,
    threshold: usize,
    config: crate::sim::value_backend::ValueConfig,
) -> Result<BoundedIdentifiers, EmitError> {
    execution.validate().map_err(EmitError::InvalidIr)?;
    let capacity = execution
        .packed_capacity()
        .map_err(EmitError::InvalidIr)?
        .max(64);
    if capacity >= u128::from(super::LLG_WIDTH_LIMIT) {
        return Err(EmitError::new(format!(
            "packed width {capacity} reaches the C runtime exclusive limit {}",
            super::LLG_WIDTH_LIMIT
        )));
    }
    let prepare_stage = crate::profile::Stage::new("render.prepare");
    let (_, upper_bounds) = render_coroutine_functions(
        &execution,
        config.backend,
        &super::constants::PackedConstants::default(),
        &super::context::SampledReads::default(),
        threshold,
    )
    .map_err(EmitError::new)?;
    let forced = upper_bounds
        .iter()
        .filter_map(|(function, size)| {
            super::frame_layout::requires_arena(*size, execution.analysis().options().embed_limit)
                .then_some(*function)
        })
        .collect::<BTreeSet<_>>();
    if &forced == execution.analysis().forced_arena_callees() {
        drop(prepare_stage);
        return render_model(execution, threshold, config).map_err(EmitError::new);
    }
    #[cfg(test)]
    if matches!(execution, Cow::Borrowed(_)) {
        PREPARE_MODEL_CLONES.with(|count| count.set(count.get() + 1));
    }
    let mut execution = execution.into_owned();
    execution
        .reanalyze_with_forced_arena_callees(&forced)
        .map_err(EmitError::InvalidIr)?;
    drop(prepare_stage);
    render_model(Cow::Owned(execution), threshold, config).map_err(EmitError::new)
}

struct CoroutineArtifact {
    source: String,
    layout: super::frame_layout::FrameLayout,
    frame_type: String,
    desc_name: String,
    display_name: String,
    location: String,
    owner: CoroutineId,
    root: bool,
    shared_entry: Option<String>,
    net_batches: super::owned::net_batches::ProcessTables,
    /// Resume points of a recursive subprogram's coroutine, numbered during
    /// emission; other coroutines take their sites from the analysis.
    recursive_sites: Option<usize>,
    /// A root whose waits make a run without future events a deadlock
    /// (`LLG_DESC_BLOCKABLE`): an `initial` procedure. Branches and
    /// subprograms take the flag of the process that starts them at run time.
    blockable: bool,
    /// A VPI thread root (`LLG_DESC_PROCEDURAL`, 37.40): an initial or
    /// always procedure or a fork branch of a model built with the VPI
    /// catalog. Other models never set it, so their descriptors are unchanged.
    procedural: bool,
}

impl CoroutineArtifact {
    /// The name of the body's C function.
    fn body_name(&self) -> &str {
        self.desc_name
            .strip_suffix("_desc")
            .unwrap_or(&self.desc_name)
    }

    fn host_flags(&self) -> &'static str {
        match (self.blockable, self.procedural) {
            (true, true) => "LLG_DESC_BLOCKABLE | LLG_DESC_PROCEDURAL",
            (true, false) => "LLG_DESC_BLOCKABLE",
            (false, true) => "LLG_DESC_PROCEDURAL",
            (false, false) => "0",
        }
    }
}

type CoroutineArtifacts = BTreeMap<usize, CoroutineArtifact>;

/// Rendered bodies stay alive until sharing and assembly, so release the
/// growth slack of the builder that produced them. For many-instance designs
/// the slack alone was about as large as the rendered text.
fn retained(mut source: String) -> String {
    source.shrink_to_fit();
    source
}
type CoroutineUpperBounds = BTreeMap<usize, usize>;

/// Suspension-site location for coroutine backtraces: physical, with the
/// `` `line``-mapped position appended when a directive maps it.
fn origin_location(origin: &crate::sim::semantic::Origin) -> String {
    origin.location()
}

/// Bodies per source location, the provenance part of an instance-sharing
/// key. A body with outlined statement runs is never shared
/// (`sharing::normalize`), so bodies whose location occurs at least
/// `threshold` times keep their statements inline: they may form a sharing
/// group. Bodies at any other location can never be shared and outline
/// their long runs (`owned/outline.rs`).
struct OutlinePolicy {
    threshold: usize,
    counts: HashMap<String, usize>,
}

impl OutlinePolicy {
    fn new(threshold: usize, locations: impl IntoIterator<Item = String>) -> Self {
        let mut counts = HashMap::new();
        if threshold != usize::MAX {
            for location in locations {
                *counts.entry(location).or_insert(0) += 1;
            }
        }
        Self { threshold, counts }
    }

    fn outlines(&self, location: &str) -> bool {
        self.counts.get(location).copied().unwrap_or(0) < self.threshold
    }
}

fn function_outline_policy(model: &IrModel, threshold: usize) -> OutlinePolicy {
    OutlinePolicy::new(
        threshold,
        model
            .funcs
            .iter()
            .map(|function| origin_location(function.origin())),
    )
}

fn render_coroutine_functions(
    execution: &ExecutionModel,
    backend: crate::sim::value_backend::ValueBackend,
    constants: &super::constants::PackedConstants,
    sampled_reads: &super::context::SampledReads,
    threshold: usize,
) -> Result<(CoroutineArtifacts, CoroutineUpperBounds), String> {
    let model = execution.ir();
    let names = super::owned::StorageNames::new(model);
    let policy = function_outline_policy(model, threshold);
    let mut artifacts = BTreeMap::new();
    let mut upper_bounds = BTreeMap::new();
    for &index in execution.analysis().callee_first_functions() {
        let function = &model.funcs[index];
        let ctx = RCtx {
            value_backend: backend,
            model,
            effects: execution.analysis().effects(),
            func: Some(function),
            sampled: false,
            activation_label: None,
            constants: Some(constants),
            sampled_reads,
        };
        let location = origin_location(function.origin());
        let (source, layout) = super::owned::model::coroutine_function(
            &ctx,
            function,
            index,
            execution.analysis(),
            &upper_bounds,
            &names,
            policy.outlines(&location),
        )?;
        let upper_bound = layout
            .upper_bound()
            .map_err(|error| locate_at_origin(function.origin(), error))?;
        upper_bounds.insert(index, upper_bound);
        artifacts.insert(
            index,
            CoroutineArtifact {
                source: retained(source),
                layout,
                frame_type: format!("{}_frame_t", function.c_name),
                desc_name: format!("{}_desc", function.c_name),
                display_name: function.diagnostic_name().to_owned(),
                location,
                owner: CoroutineId::Function(index),
                root: false,
                shared_entry: None,
                net_batches: Default::default(),
                recursive_sites: None,
                blockable: false,
                procedural: false,
            },
        );
    }
    Ok((artifacts, upper_bounds))
}

/// Coroutines of recursive subprograms (see `execution::recursion`). Each
/// source holds `<fn>_co` and the plain-ABI entry `<fn>` that drives it.
fn render_recursive_functions(
    execution: &ExecutionModel,
    backend: crate::sim::value_backend::ValueBackend,
    constants: &super::constants::PackedConstants,
    sampled_reads: &super::context::SampledReads,
) -> Result<CoroutineArtifacts, String> {
    let model = execution.ir();
    let names = super::owned::StorageNames::new(model);
    let mut artifacts = BTreeMap::new();
    for (index, function) in model.funcs.iter().enumerate() {
        if !execution.analysis().is_recursive_function(index) {
            continue;
        }
        let ctx = RCtx {
            value_backend: backend,
            model,
            effects: execution.analysis().effects(),
            func: Some(function),
            sampled: false,
            activation_label: None,
            constants: Some(constants),
            sampled_reads,
        };
        let (source, layout, sites) = super::owned::model::recursive_function(
            &ctx,
            function,
            index,
            execution.analysis(),
            &names,
        )?;
        artifacts.insert(
            index,
            CoroutineArtifact {
                source: retained(source),
                layout,
                frame_type: format!("{}_co_frame_t", function.c_name),
                desc_name: format!("{}_co_desc", function.c_name),
                display_name: function.diagnostic_name().to_owned(),
                location: origin_location(function.origin()),
                owner: CoroutineId::Function(index),
                root: false,
                shared_entry: None,
                net_batches: Default::default(),
                recursive_sites: Some(sites),
                blockable: false,
                procedural: false,
            },
        );
    }
    Ok(artifacts)
}

/// Render every non-final process as a coroutine. An owned model releases
/// each process's typed operations once its body exists, so the rendered
/// text does not accumulate on top of the complete execution IR.
fn render_coroutine_processes(
    execution: &mut Cow<'_, ExecutionModel>,
    backend: crate::sim::value_backend::ValueBackend,
    constants: &super::constants::PackedConstants,
    sampled_reads: &super::context::SampledReads,
    upper_bounds: &BTreeMap<usize, usize>,
    threshold: usize,
) -> Result<(Vec<Option<CoroutineArtifact>>, Vec<MemberFunction>), String> {
    let count = execution.processes().len();
    let mut artifacts = Vec::with_capacity(count);
    let mut members = Vec::with_capacity(execution.combinational().members());
    let policy = {
        let model = execution.ir();
        OutlinePolicy::new(
            threshold,
            execution
                .processes()
                .iter()
                .map(|executable| &model.processes[executable.semantic_process])
                .filter(|process| process.kind() != IrProcessKind::Final)
                .map(|process| origin_location(process.origin())),
        )
    };
    match execution {
        Cow::Borrowed(execution) => {
            let model = execution.ir();
            let names = super::owned::StorageNames::new(model);
            let tables = RenderTables {
                backend,
                constants,
                sampled_reads,
                names: &names,
                policy: &policy,
            };
            for (index, executable) in execution.processes().iter().enumerate() {
                if let Some(evaluation) = execution.combinational().evaluation(model, executable) {
                    members.push(render_member_function(
                        model,
                        executable,
                        index,
                        &evaluation,
                        execution.analysis(),
                        tables,
                    )?);
                    artifacts.push(None);
                    continue;
                }
                artifacts.push(render_coroutine_process(
                    model,
                    executable,
                    index,
                    execution.analysis(),
                    execution.domains().is_member(executable),
                    tables,
                    upper_bounds,
                )?);
            }
        }
        Cow::Owned(execution) => {
            let (model, processes, analysis, combinational, domains) = execution.emission_parts();
            let names = super::owned::StorageNames::new(model);
            let tables = RenderTables {
                backend,
                constants,
                sampled_reads,
                names: &names,
                policy: &policy,
            };
            for (index, executable) in processes.iter_mut().enumerate() {
                if let Some(evaluation) = combinational.evaluation(model, executable) {
                    members.push(render_member_function(
                        model,
                        executable,
                        index,
                        &evaluation,
                        analysis,
                        tables,
                    )?);
                    executable.release_operations();
                    artifacts.push(None);
                    continue;
                }
                let domain_member = domains.is_member(executable);
                let artifact = render_coroutine_process(
                    model,
                    executable,
                    index,
                    analysis,
                    domain_member,
                    tables,
                    upper_bounds,
                )?;
                if artifact.is_some() {
                    executable.release_operations();
                }
                artifacts.push(artifact);
            }
        }
    }
    Ok((artifacts, members))
}

/// A combinational member rendered as a plain function
/// (`owned::model::member_function`) in place of its process.
struct MemberFunction {
    /// Its process, by index in `ExecutionModel::processes`.
    process: usize,
    /// The process C name, which the function takes.
    name: String,
    source: String,
    /// The net drive tables and site state its body names.
    tables: super::owned::net_batches::ProcessTables,
    /// Its literal payloads may vary per instance (`sharing::generate_iteration`
    /// or a port link).
    generated: bool,
}

fn render_member_function(
    model: &IrModel,
    executable: &ExecutionProcess,
    index: usize,
    evaluation: &crate::sim::execution::MemberEvaluation<'_>,
    analysis: &ExecutionAnalysis,
    tables: RenderTables<'_, '_>,
) -> Result<MemberFunction, String> {
    let ctx = RCtx {
        value_backend: tables.backend,
        model,
        effects: analysis.effects(),
        func: None,
        sampled: false,
        activation_label: None,
        constants: Some(tables.constants),
        sampled_reads: tables.sampled_reads,
    };
    let process = &model.processes[executable.semantic_process];
    let (source, net_tables) =
        super::owned::model::member_function(&ctx, process, evaluation, tables.names)?;
    Ok(MemberFunction {
        process: index,
        name: process.c_name.clone(),
        source: retained(source),
        tables: net_tables,
        generated: sharing::generate_iteration(process.label()) || process.port_link(),
    })
}

/// Model-wide rendering inputs shared by every process body.
#[derive(Clone, Copy)]
struct RenderTables<'r, 'm> {
    backend: crate::sim::value_backend::ValueBackend,
    constants: &'r super::constants::PackedConstants,
    sampled_reads: &'r super::context::SampledReads,
    names: &'r super::owned::StorageNames<'m>,
    policy: &'r OutlinePolicy,
}

fn render_coroutine_process(
    model: &IrModel,
    executable: &ExecutionProcess,
    index: usize,
    analysis: &ExecutionAnalysis,
    domain_member: bool,
    tables: RenderTables<'_, '_>,
    upper_bounds: &BTreeMap<usize, usize>,
) -> Result<Option<CoroutineArtifact>, String> {
    let ctx = RCtx {
        value_backend: tables.backend,
        model,
        effects: analysis.effects(),
        func: None,
        sampled: false,
        activation_label: None,
        constants: Some(tables.constants),
        sampled_reads: tables.sampled_reads,
    };
    let process = &model.processes[executable.semantic_process];
    if process.kind() == IrProcessKind::Final {
        return Ok(None);
    }
    let location = origin_location(process.origin());
    let (source, layout, net_batches) = super::owned::model::coroutine_process(
        &ctx,
        process,
        index,
        executable,
        analysis,
        upper_bounds,
        tables.names,
        tables.policy.outlines(&location),
        domain_member,
    )?;
    Ok(Some(CoroutineArtifact {
        source: retained(source),
        layout,
        frame_type: format!("{}_frame_t", process.c_name),
        desc_name: format!("{}_desc", process.c_name),
        display_name: process.label().to_owned(),
        location,
        owner: CoroutineId::Process(index),
        root: true,
        shared_entry: None,
        net_batches,
        recursive_sites: None,
        blockable: process.kind() == IrProcessKind::Initial,
        procedural: model.vpi_catalog
            && matches!(
                process.kind(),
                IrProcessKind::Initial
                    | IrProcessKind::Always
                    | IrProcessKind::Comb
                    | IrProcessKind::Latch
                    | IrProcessKind::FlipFlop
            ),
    }))
}

fn render_coroutine_branches(
    execution: &ExecutionModel,
    backend: crate::sim::value_backend::ValueBackend,
    constants: &super::constants::PackedConstants,
    sampled_reads: &super::context::SampledReads,
    upper_bounds: &BTreeMap<usize, usize>,
    threshold: usize,
) -> Result<BTreeMap<CoroutineId, CoroutineArtifact>, String> {
    fn fork_branch(pre: &crate::sim::ir::IrPreFn) -> bool {
        matches!(
            pre,
            crate::sim::ir::IrPreFn::Branch { .. } | crate::sim::ir::IrPreFn::CapturedBranch { .. }
        )
    }
    let model = execution.ir();
    let ctx = RCtx {
        value_backend: backend,
        model,
        effects: execution.analysis().effects(),
        func: None,
        sampled: false,
        activation_label: None,
        constants: Some(constants),
        sampled_reads,
    };
    let names = super::owned::StorageNames::new(model);
    let mut artifacts = BTreeMap::new();
    // Sharing keys separate function and process branches.
    let function_branches = model
        .funcs
        .iter()
        .enumerate()
        .flat_map(|(function, definition)| {
            (0..definition.pre_fns.len())
                .filter(move |&helper| {
                    execution
                        .analysis()
                        .is_coroutine(CoroutineId::FunctionBranch { function, helper })
                })
                .map(move |_| format!("f:{}", origin_location(definition.origin())))
        });
    let process_branches = model
        .processes
        .iter()
        .enumerate()
        .flat_map(|(process, definition)| {
            (0..definition.pre_fns.len())
                .filter(move |&helper| {
                    execution
                        .analysis()
                        .is_coroutine(CoroutineId::ProcessBranch { process, helper })
                })
                .map(move |_| format!("p:{}", origin_location(definition.origin())))
        });
    let policy = OutlinePolicy::new(threshold, function_branches.chain(process_branches));
    for (function, definition) in model.funcs.iter().enumerate() {
        for (helper, pre) in definition.pre_fns.iter().enumerate() {
            let owner = CoroutineId::FunctionBranch { function, helper };
            if !execution.analysis().is_coroutine(owner) {
                continue;
            }
            let location = origin_location(definition.origin());
            let (source, layout) = super::owned::model::coroutine_branch(
                &ctx,
                pre,
                Some(definition),
                owner,
                execution.analysis(),
                upper_bounds,
                &names,
                policy.outlines(&format!("f:{location}")),
            )
            .map_err(|error| locate_at_origin(definition.origin(), error))?;
            let name = pre.c_name();
            artifacts.insert(
                owner,
                CoroutineArtifact {
                    source: retained(source),
                    layout,
                    frame_type: format!("{name}_frame_t"),
                    desc_name: format!("{name}_desc"),
                    display_name: format!("{}.fork", definition.diagnostic_name()),
                    location,
                    owner,
                    root: true,
                    shared_entry: None,
                    net_batches: Default::default(),
                    recursive_sites: None,
                    blockable: false,
                    procedural: model.vpi_catalog && fork_branch(pre),
                },
            );
        }
    }
    for (process, definition) in model.processes.iter().enumerate() {
        for (helper, pre) in definition.pre_fns.iter().enumerate() {
            let owner = CoroutineId::ProcessBranch { process, helper };
            if !execution.analysis().is_coroutine(owner) {
                continue;
            }
            let location = origin_location(definition.origin());
            let (source, layout) = super::owned::model::coroutine_branch(
                &ctx,
                pre,
                None,
                owner,
                execution.analysis(),
                upper_bounds,
                &names,
                policy.outlines(&format!("p:{location}")),
            )
            .map_err(|error| locate_at_origin(definition.origin(), error))?;
            let name = pre.c_name();
            artifacts.insert(
                owner,
                CoroutineArtifact {
                    source: retained(source),
                    layout,
                    frame_type: format!("{name}_frame_t"),
                    desc_name: format!("{name}_desc"),
                    display_name: format!("{}.fork", definition.label()),
                    location,
                    owner,
                    root: true,
                    shared_entry: None,
                    net_batches: Default::default(),
                    recursive_sites: None,
                    blockable: false,
                    procedural: model.vpi_catalog && fork_branch(pre),
                },
            );
        }
    }
    Ok(artifacts)
}

/// Descriptors nothing may reference: callback hosts
/// ([`crate::sim::ir::IrProcess::callback_host`]) and coroutine subroutines
/// no call reaches (SIM-008).
fn unreferenced_descs(execution: &ExecutionModel) -> BTreeSet<String> {
    let model = execution.ir();
    model
        .processes
        .iter()
        .filter(|process| process.callback_host())
        .map(|process| format!("{}_desc", process.c_name()))
        .chain(
            execution
                .analysis()
                .callee_first_functions()
                .iter()
                .map(|&index| format!("{}_desc", model.funcs[index].c_name)),
        )
        .collect()
}

fn desc_attributes(unreferenced: &BTreeSet<String>, desc: &str) -> &'static str {
    if unreferenced.contains(desc) {
        " LLG_MAYBE_UNUSED"
    } else {
        ""
    }
}

/// The frame-size guard of one coroutine. Every coroutine of one frame type
/// has the same bound, so each distinct guard is emitted once per model.
fn frame_size_assertion(
    artifact: &CoroutineArtifact,
    emitted: &mut HashSet<String>,
) -> Result<String, String> {
    let frame_upper_bound = if artifact.recursive_sites.is_some() {
        artifact.layout.upper_bound()?
    } else if artifact.shared_entry.is_some() {
        artifact.layout.shared_root_upper_bound()?
    } else {
        artifact.layout.upper_bound()?
    };
    let assertion = format!("#if UINTPTR_MAX == UINT64_MAX\n_Static_assert(sizeof({}) <= {frame_upper_bound}, \"coroutine frame exceeds selected layout estimate\");\n#endif\n", artifact.frame_type);
    Ok(if emitted.insert(assertion.clone()) {
        assertion
    } else {
        String::new()
    })
}

fn render_coroutine_metadata(
    artifact: &CoroutineArtifact,
    analysis: &ExecutionAnalysis,
    model: &IrModel,
    unreferenced_descs: &BTreeSet<String>,
    assertions: &mut HashSet<String>,
) -> Result<String, String> {
    render_coroutine_metadata_unlocated(artifact, analysis, model, unreferenced_descs, assertions)
        .map_err(|error| locate_at(&artifact.location, error))
}

fn render_coroutine_metadata_unlocated(
    artifact: &CoroutineArtifact,
    analysis: &ExecutionAnalysis,
    model: &IrModel,
    unreferenced_descs: &BTreeSet<String>,
    assertions: &mut HashSet<String>,
) -> Result<String, String> {
    let mut out = frame_size_assertion(artifact, assertions)?;
    if let Some(count) = artifact.recursive_sites {
        out.push_str(&render_recursive_metadata(artifact, count)?);
        return Ok(out);
    }
    let (rows, count) = render_site_rows(artifact, analysis, model)?;
    out.push_str(&format!(
        "static const llg_co_site_t {}_sites[{count}] = {{\n{rows}}};\n",
        artifact.desc_name,
    ));
    let entry = artifact
        .desc_name
        .strip_suffix("_desc")
        .ok_or_else(|| format!("invalid coroutine descriptor name {}", artifact.desc_name))?;
    out.push_str(&format!(
        "static const llg_co_desc_t {}{} = {{ {}, {}, sizeof({}), {}_sites, {count}, {} }};\n",
        artifact.desc_name,
        desc_attributes(unreferenced_descs, &artifact.desc_name),
        artifact.shared_entry.as_deref().unwrap_or(entry),
        c_string_literal(&artifact.display_name),
        artifact.frame_type,
        artifact.desc_name,
        artifact.host_flags(),
    ));
    Ok(out)
}

/// Resume-site rows of a coroutine's descriptor (`{0}` for state 0, then
/// one row per resume point) and their count.
fn render_site_rows(
    artifact: &CoroutineArtifact,
    analysis: &ExecutionAnalysis,
    model: &IrModel,
) -> Result<(String, usize), String> {
    let sites = analysis
        .sites(artifact.owner)
        .ok_or_else(|| format!("missing coroutine sites for {:?}", artifact.owner))?;
    let mut ordered = sites.values().collect::<Vec<_>>();
    ordered.sort_by_key(|site| site.resume());
    let count = ordered.len() + 1;
    let mut out = "    {0},\n".to_owned();
    for site in ordered {
        let call = artifact
            .layout
            .calls()
            .iter()
            .find(|call| call.resume == site.resume());
        let (callee, offset) = match (site.operation(), site.mechanism(), call) {
            (
                SuspensionOperation::Call {
                    callee: Some(callee),
                },
                Some(CallMechanism::Polled { .. }),
                Some(call),
            ) => (
                format!("&{}_desc", model.funcs[*callee].c_name),
                format!("offsetof({}, {})", artifact.frame_type, call.path),
            ),
            _ => ("NULL".to_owned(), "0".to_owned()),
        };
        out.push_str(&format!(
            "    {{ {callee}, {offset}, 0, {} }},\n",
            c_string_literal(
                &site
                    .origin()
                    .map(origin_location)
                    .unwrap_or_else(|| artifact.location.clone())
            )
        ));
    }
    Ok((out, count))
}

/// One descriptor for every member of a shared root-process class whose
/// resume-site tables are identical: members then differ only in their
/// record and spawn label, so per-member descriptors would repeat the same
/// entry, frame size and sites. Its name is NULL; backtraces label the root
/// frame with the process name instead. Returns the class's metadata, or
/// nothing when some member's sites or host flags differ (those keep their
/// own descriptors).
fn render_class_descriptor(
    class: &mut super::owned::model::SpawnClass,
    processes: &[Option<CoroutineArtifact>],
    analysis: &ExecutionAnalysis,
    model: &IrModel,
    assertions: &mut HashSet<String>,
) -> Result<String, String> {
    let mut shared = None;
    for owner in &class.members {
        let CoroutineId::Process(index) = owner else {
            return Ok(String::new());
        };
        let artifact = processes
            .get(*index)
            .and_then(Option::as_ref)
            .ok_or_else(|| format!("missing shared process artifact {index}"))?;
        let rows = render_site_rows(artifact, analysis, model)?;
        match &shared {
            None => shared = Some((artifact, rows)),
            Some((first_artifact, first))
                if *first == rows
                    && first_artifact.blockable == artifact.blockable
                    && first_artifact.procedural == artifact.procedural => {}
            Some(_) => return Ok(String::new()),
        }
    }
    let Some((artifact, (rows, count))) = shared else {
        return Ok(String::new());
    };
    let desc = format!("{}_desc", class.body);
    let mut out = frame_size_assertion(artifact, assertions)?;
    out.push_str(&format!(
        "static const llg_co_site_t {desc}_sites[{count}] = {{\n{rows}}};\n\
         static const llg_co_desc_t {desc} = {{ {}, NULL, sizeof({}), {desc}_sites, {count}, {} }};\n",
        class.body,
        class.frame,
        artifact.host_flags(),
    ));
    class.desc = Some(desc);
    Ok(out)
}

/// Collector frame maps (SIM-018): for every coroutine whose suspended frame
/// can hold handles, the traced field offsets at each resume state, and the
/// descriptor table registering them. Identical maps (instances of one
/// process or task) share one table, and the states of one frame share slots.
/// Recursive subprogram coroutines run synchronously inside a process turn and
/// are never suspended at a collection, so they have none.
fn render_gc_frame_maps<'a>(
    artifacts: impl Iterator<Item = &'a CoroutineArtifact>,
    analysis: &ExecutionAnalysis,
    class_descs: &BTreeMap<CoroutineId, String>,
) -> Result<String, String> {
    let mut tables = String::new();
    let mut names = HashMap::new();
    let mut registrations = Vec::new();
    let mut registered = HashSet::new();
    for artifact in artifacts {
        if artifact.recursive_sites.is_some() || artifact.layout.gc_map().is_empty() {
            continue;
        }
        // Members of a shared class register their one descriptor once.
        let desc = class_descs
            .get(&artifact.owner)
            .unwrap_or(&artifact.desc_name);
        if !registered.insert(desc.clone()) {
            continue;
        }
        let states = analysis
            .sites(artifact.owner)
            .ok_or_else(|| format!("missing coroutine sites for {:?}", artifact.owner))?
            .len()
            + 1;
        if let Some((state, _)) = artifact
            .layout
            .gc_map()
            .iter()
            .find(|(state, _)| *state as usize >= states)
        {
            return Err(format!(
                "collector frame map of {} names resume state {state} beyond its {states} sites",
                artifact.desc_name
            ));
        }
        let (runs, first, count) =
            super::frame_layout::gc_slot_runs(artifact.layout.gc_map(), states);
        let mut slots = String::new();
        for slot in runs {
            slots.push_str(&format!(
                "{{ (uint32_t)offsetof({}, {}), {} }}, ",
                artifact.frame_type, slot.path, slot.kind
            ));
        }
        let join = |values: &[usize]| {
            values
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (first, count) = (join(&first), join(&count));
        let key = format!("{slots}|{first}|{count}");
        let next = names.len();
        let name = names
            .entry(key)
            .or_insert_with(|| {
                let name = format!("llg_gc_frame_map_{next}");
                tables.push_str(&format!(
                    "static const llg_gc_frame_slot_t {name}_slots[] = {{ {slots}}};\nstatic const uint32_t {name}_first[{states}] = {{ {first} }};\nstatic const uint32_t {name}_count[{states}] = {{ {count} }};\nstatic const llg_gc_frame_map_t {name} = {{ {name}_slots, {name}_first, {name}_count, {states} }};\n"
                ));
                name
            })
            .clone();
        registrations.push((desc.clone(), name));
    }
    if registrations.is_empty() {
        return Ok(String::new());
    }
    tables.push_str("static const struct { const llg_co_desc_t* desc; const llg_gc_frame_map_t* map; } llg_model_gc_frames[] = {\n");
    for (desc, map) in registrations {
        tables.push_str(&format!("    {{ &{desc}, &{map} }},\n"));
    }
    tables.push_str("};\n");
    Ok(tables)
}

/// Descriptor of a recursive subprogram's coroutine. Its resume points are
/// arena calls, which backtraces follow through the anchor chain, so every
/// site records no static callee.
fn render_recursive_metadata(artifact: &CoroutineArtifact, count: usize) -> Result<String, String> {
    let mut out = String::new();
    let location = c_string_literal(&artifact.location);
    out.push_str(&format!(
        "static const llg_co_site_t {}_sites[{}] = {{\n    {{0}},\n",
        artifact.desc_name,
        count + 1
    ));
    for _ in 0..count {
        out.push_str(&format!("    {{ NULL, 0, 0, {location} }},\n"));
    }
    out.push_str("};\n");
    let entry = artifact
        .desc_name
        .strip_suffix("_desc")
        .ok_or_else(|| format!("invalid coroutine descriptor name {}", artifact.desc_name))?;
    out.push_str(&format!(
        "static const llg_co_desc_t {} = {{ {entry}, {}, sizeof({}), {}_sites, {}, 0 }};\n",
        artifact.desc_name,
        c_string_literal(&artifact.display_name),
        artifact.frame_type,
        artifact.desc_name,
        count + 1
    ));
    Ok(out)
}

/// One frame typedef shared by every coroutine whose layout it describes.
struct SharedFrameType {
    name: String,
    typedef: String,
    root: bool,
    anchored: bool,
}

/// Emit one typedef per distinct coroutine frame layout.
///
/// Every instance of one process or task (generate loops, repeated module
/// instances) has an identical frame layout, so a struct per coroutine
/// repeated the same definition thousands of times. Frames are grouped by
/// their rendered layout after replacing each embedded callee frame type with
/// its own group, so grouping is exact and independent of function names.
/// Artifacts are visited callee-first, so a callee's group always exists when
/// a caller is grouped. A layout used by one coroutine keeps its
/// `<fn>_frame_t` name; a shared layout is named `llg_shared_frame_<k>_t`.
/// Each artifact's `frame_type` and source are rewritten to the shared name;
/// the returned list holds each typedef once, in callee-first order. The
/// overlaid structs a frame names instead of nesting them past
/// [`super::MAX_NESTED_DEFINITIONS`] are `llg_frame_part_<n>_t`, numbered
/// across the model and defined before the frame.
fn share_frame_types(
    execution: &ExecutionModel,
    functions: &mut CoroutineArtifacts,
    recursive: &mut CoroutineArtifacts,
    processes: &mut [Option<CoroutineArtifact>],
    branches: &mut BTreeMap<CoroutineId, CoroutineArtifact>,
) -> Result<Vec<SharedFrameType>, String> {
    const SELF_NAME: &str = "__llg_frame_self__";
    const GROUP_PREFIX: &str = "__llg_frame_group_";
    const PART_PREFIX: &str = "__llg_frame_part_";
    let mut by_index = functions
        .iter_mut()
        .map(|(index, artifact)| (*index, artifact))
        .collect::<BTreeMap<_, _>>();
    let mut ordered = Vec::new();
    for index in execution.analysis().callee_first_functions() {
        if let Some(artifact) = by_index.remove(index) {
            ordered.push(artifact);
        }
    }
    ordered.extend(by_index.into_values());
    // Recursive coroutines embed no callee frames; any order is callee-first.
    ordered.extend(recursive.values_mut());
    ordered.extend(processes.iter_mut().flatten());
    ordered.extend(branches.values_mut());

    // Group every frame by its layout text with callee frame types replaced
    // by group tokens.
    let mut group_of_type = HashMap::<String, usize>::new();
    let mut group_by_key = HashMap::<String, usize>::new();
    let mut groups = Vec::<(String, String, usize)>::new(); // key, first type, members
    let mut member_groups = Vec::with_capacity(ordered.len());
    for artifact in &ordered {
        let text = artifact
            .layout
            .render_typedef(SELF_NAME, |part| format!("{PART_PREFIX}{part}__"))?;
        let key = rewrite_identifiers(&text, |identifier| {
            group_of_type
                .get(identifier)
                .map(|group| format!("{GROUP_PREFIX}{group}__"))
        });
        let group = match group_by_key.get(&key) {
            Some(group) => *group,
            None => {
                groups.push((key.clone(), artifact.frame_type.clone(), 0));
                group_by_key.insert(key, groups.len() - 1);
                groups.len() - 1
            }
        };
        groups[group].2 += 1;
        group_of_type.insert(artifact.frame_type.clone(), group);
        member_groups.push(group);
    }

    let mut shared = 0usize;
    let names = groups
        .iter()
        .map(|(_, first_type, members)| {
            if *members > 1 {
                shared += 1;
                format!("llg_shared_frame_{}_t", shared - 1)
            } else {
                first_type.clone()
            }
        })
        .collect::<Vec<_>>();
    // The structs a frame names instead of nesting them are numbered across
    // the model.
    let mut parts = 0usize;
    let mut frame_types = groups
        .iter()
        .zip(&names)
        .map(|((key, _, _), name)| {
            let first = parts;
            let typedef = rewrite_identifiers(key, |identifier| {
                if identifier == SELF_NAME {
                    return Some(name.clone());
                }
                if let Some(part) = identifier
                    .strip_prefix(PART_PREFIX)
                    .and_then(|rest| rest.strip_suffix("__"))
                    .and_then(|part| part.parse::<usize>().ok())
                {
                    parts = parts.max(first + part + 1);
                    return Some(format!("llg_frame_part_{}_t", first + part));
                }
                identifier
                    .strip_prefix(GROUP_PREFIX)
                    .and_then(|rest| rest.strip_suffix("__"))
                    .and_then(|group| group.parse::<usize>().ok())
                    .and_then(|group| names.get(group).cloned())
            });
            SharedFrameType {
                name: name.clone(),
                typedef,
                root: false,
                anchored: false,
            }
        })
        .collect::<Vec<_>>();

    let renamed = group_of_type
        .iter()
        .filter(|(original, group)| **original != names[**group])
        .map(|(original, group)| (original.clone(), names[*group].clone()))
        .collect::<HashMap<_, _>>();
    let filter = renamed.keys().map(String::as_str).collect::<NameFilter>();
    for (artifact, group) in ordered.into_iter().zip(member_groups) {
        if artifact.root {
            frame_types[group].root = true;
        } else {
            frame_types[group].anchored = true;
        }
        artifact.frame_type = names[group].clone();
        if !renamed.is_empty() {
            artifact.source = rewrite_names(&artifact.source, filter, |identifier| {
                renamed.get(identifier)
            });
        }
    }
    Ok(frame_types)
}

/// How the runtime finds the running process of `artifact`: its root
/// descriptor and, for a member of a shared body class, which spawns with
/// the class descriptor (when it has one) and its instance record
/// (lifecycle.rs), that record and its offset in the root frame.
fn process_identity(
    artifact: &CoroutineArtifact,
    spawns: &super::owned::model::SharedSpawns,
) -> Option<(String, Option<(String, String)>)> {
    let entry = artifact.desc_name.strip_suffix("_desc")?;
    Some(match spawns.members.get(entry) {
        Some((class, member)) => {
            let class = &spawns.classes[*class];
            (
                class
                    .desc
                    .clone()
                    .unwrap_or_else(|| artifact.desc_name.clone()),
                Some((
                    format!("&{}[{member}]", class.records),
                    format!("offsetof({}, _llg_instance)", class.frame),
                )),
            )
        }
        None => (artifact.desc_name.clone(), None),
    })
}

/// The storage each evaluate-then-wait continuous driver assigns, by process
/// index, read from the final process bodies before rendering releases
/// them. Only a catalog model needs it: a release through VPI wakes these
/// processes (`redrive_process_rows`).
fn redrive_driver_targets(
    execution: &ExecutionModel,
) -> Vec<(usize, Vec<crate::sim::ir::IrRedriveTarget>)> {
    let model = execution.ir();
    if !model.vpi_catalog {
        return Vec::new();
    }
    execution
        .processes()
        .iter()
        .enumerate()
        .filter_map(|(index, executable)| {
            let process = &model.processes[executable.semantic_process];
            if !matches!(process.shape, crate::sim::ir::IrShape::SensLoop { .. }) {
                return None;
            }
            let targets = process.redrive_targets(
                model,
                executable
                    .blocks
                    .iter()
                    .flat_map(|block| block.operations.iter()),
            );
            (!targets.is_empty()).then_some((index, targets))
        })
        .collect()
}

/// The continuous driver processes a release through VPI wakes (10.6.2,
/// 38.34): for each variable or array a final evaluate-then-wait driver
/// assigns (`redrive_driver_targets`), the process that runs it. Passes may
/// have merged or reordered drivers; whatever process now assigns the
/// variable is the one to wake, and waking one that assigns more is
/// harmless. A run-once driver has no process left to wake: its constant
/// or run-once row re-establishes it.
fn redrive_process_rows(
    execution: &ExecutionModel,
    drivers: Vec<(usize, Vec<crate::sim::ir::IrRedriveTarget>)>,
    processes: &[Option<CoroutineArtifact>],
    spawns: &super::owned::model::SharedSpawns,
    members: &super::owned::model::CombMembers,
) -> Vec<super::owned::model::ProcessRow> {
    use super::owned::model::RedriveWaker;
    let model = execution.ir();
    let mut rows = Vec::new();
    for (index, targets) in drivers {
        let member = execution.processes().get(index).and_then(|executable| {
            members.row(&model.processes[executable.semantic_process].c_name)
        });
        let waker = if let Some(member) = member {
            RedriveWaker::Member(member)
        } else {
            let Some((desc, record)) = processes
                .get(index)
                .and_then(Option::as_ref)
                .and_then(|artifact| process_identity(artifact, spawns))
            else {
                continue;
            };
            RedriveWaker::Process { desc, record }
        };
        rows.extend(
            targets
                .into_iter()
                .map(|target| super::owned::model::ProcessRow {
                    target,
                    waker: waker.clone(),
                }),
        );
    }
    rows
}

/// The gate process of each sequential UDP the VPI catalog lets
/// `vpi_put_value` set (38.34), by IR process C name: the inertial handle
/// of a delayed output and the root descriptor (and shared-body instance
/// record) the bridge finds the running process by. A process whose body
/// keeps any other per-site state gets no site, and the put is refused.
fn udp_put_sites(
    model: &IrModel,
    processes: &[Option<CoroutineArtifact>],
    spawns: &super::owned::model::SharedSpawns,
) -> vpi::UdpPutSites {
    let wanted = model
        .vpi_objects
        .iter()
        .filter_map(|object| object.udp_put.as_ref().map(|(_, process)| process.as_str()))
        .collect::<HashSet<_>>();
    let mut sites = vpi::UdpPutSites::new();
    if wanted.is_empty() || !model.vpi_catalog {
        return sites;
    }
    for (index, process) in model.processes.iter().enumerate() {
        if !wanted.contains(process.c_name.as_str()) {
            continue;
        }
        let Some(artifact) = processes.get(index).and_then(Option::as_ref) else {
            continue;
        };
        // An undelayed output keeps no site state; a delayed one keeps
        // exactly one scalar inertial driver handle.
        let statics = &artifact.net_batches.statics;
        if statics.len() > 1
            || statics
                .iter()
                .any(|site| site.ty != "llg_inertial_t*" || site.len.is_some())
        {
            continue;
        }
        let Some((desc, record)) = process_identity(artifact, spawns) else {
            continue;
        };
        sites.insert(
            process.c_name.clone(),
            vpi::UdpPutSite {
                handle: statics.first().map(|site| site.name.clone()),
                desc,
                record,
            },
        );
    }
    sites
}

fn render_model(
    mut execution: Cow<'_, ExecutionModel>,
    threshold: usize,
    config: crate::sim::value_backend::ValueConfig,
) -> Result<BoundedIdentifiers, String> {
    let artifact_stage = crate::profile::Stage::new("render.artifacts");
    let constants = super::constants::PackedConstants::new(config.backend);
    let unreferenced_descs = unreferenced_descs(&execution);
    let sampled_reads = super::context::SampledReads::default();
    let redrive_drivers = redrive_driver_targets(&execution);
    let (mut coroutine_functions, frame_upper_bounds) = render_coroutine_functions(
        &execution,
        config.backend,
        &constants,
        &sampled_reads,
        threshold,
    )?;
    let (mut coroutine_processes, mut member_functions) = render_coroutine_processes(
        &mut execution,
        config.backend,
        &constants,
        &sampled_reads,
        &frame_upper_bounds,
        threshold,
    )?;
    let execution: &ExecutionModel = &execution;
    let model = execution.ir();
    let names = super::owned::StorageNames::new(model);
    let mut coroutine_branches = render_coroutine_branches(
        execution,
        config.backend,
        &constants,
        &sampled_reads,
        &frame_upper_bounds,
        threshold,
    )?;
    let mut recursive_functions =
        render_recursive_functions(execution, config.backend, &constants, &sampled_reads)?;
    let frame_types = share_frame_types(
        execution,
        &mut coroutine_functions,
        &mut recursive_functions,
        &mut coroutine_processes,
        &mut coroutine_branches,
    )?;
    let mut plain_functions = BTreeMap::new();
    // Caller temporaries each plain-form randomize feed uses.
    let mut feed_temps = BTreeMap::new();
    let function_policy = function_outline_policy(model, threshold);
    for (index, function) in model.funcs.iter().enumerate() {
        if !super::owned::model::inline_template(function)
            && !coroutine_functions.contains_key(&index)
            && !recursive_functions.contains_key(&index)
        {
            let ctx = RCtx {
                value_backend: config.backend,
                model,
                effects: execution.analysis().effects(),
                func: Some(function),
                sampled: false,
                activation_label: None,
                constants: Some(&constants),
                sampled_reads: &sampled_reads,
            };
            let (source, temps) = super::owned::model::function(
                &ctx,
                function,
                &names,
                function_policy.outlines(&origin_location(function.origin())),
            )?;
            if function.rand_feed.is_some() {
                feed_temps.insert(index, temps);
            }
            plain_functions.insert(index, retained(source));
        }
    }
    let net_tables = net_batches::collect(
        model,
        &coroutine_processes
            .iter()
            .flatten()
            .map(|artifact| &artifact.net_batches)
            .chain(member_functions.iter().map(|member| &member.tables))
            .collect::<Vec<_>>(),
    );
    let ctx = RCtx {
        value_backend: config.backend,
        model,
        effects: execution.analysis().effects(),
        func: None,
        sampled: false,
        activation_label: None,
        constants: Some(&constants),
        sampled_reads: &sampled_reads,
    };
    let mut evaluators = storage::condition_evaluator_sources(&ctx, &names)?;
    // Redrive functions share bodies like the condition evaluators; like
    // their processes, the ones of a generate iteration or a port link
    // differ in literal payloads only.
    let mut generated_evaluators = HashSet::new();
    for (name, source, redrive) in super::owned::model::redrive_sources(&ctx)? {
        if sharing::generate_iteration(&redrive.label) || redrive.port_link {
            generated_evaluators.insert(name.clone());
        }
        evaluators.insert(name, retained(source));
    }
    // Member functions share bodies like the evaluators: a body shared
    // between instances reads its record through `context`.
    let members = super::owned::model::CombMembers::new(
        model,
        &member_functions
            .iter()
            .map(|member| (member.process, member.name.clone()))
            .collect::<Vec<_>>(),
    );
    let mut member_processes = vec![false; execution.processes().len()];
    for member in &mut member_functions {
        member_processes[member.process] = true;
        if member.generated {
            generated_evaluators.insert(member.name.clone());
        }
        evaluators.insert(member.name.clone(), std::mem::take(&mut member.source));
    }
    drop(member_functions);
    drop(artifact_stage);
    let sharing_stage = crate::profile::Stage::new("render.sharing");
    let sharing = sharing::share(
        execution,
        &mut coroutine_functions,
        &mut coroutine_processes,
        &mut coroutine_branches,
        &mut plain_functions,
        threshold,
        sharing::AdditionalOperands {
            net_tables: &net_tables.operands,
            site_statics: &net_tables.site_statics,
            constants: &constants,
            evaluators: &mut evaluators,
            generated_evaluators: &generated_evaluators,
        },
    )?;
    let mut sharing = sharing;
    let mut assertions = HashSet::new();
    let mut class_metadata = String::new();
    for class in &mut sharing.spawns.classes {
        class_metadata.push_str(&render_class_descriptor(
            class,
            &coroutine_processes,
            execution.analysis(),
            model,
            &mut assertions,
        )?);
    }
    // Members of a class with one descriptor emit no descriptor of their own.
    let class_descs = sharing
        .spawns
        .classes
        .iter()
        .filter_map(|class| class.desc.as_ref().map(|desc| (class, desc)))
        .flat_map(|(class, desc)| {
            class
                .members
                .iter()
                .map(move |owner| (*owner, desc.clone()))
        })
        .collect::<BTreeMap<_, _>>();
    drop(sharing_stage);
    let assemble_stage = crate::profile::Stage::new("render.assemble");
    let mut out = format!(
        "// llg-generated C11 model for design `{}`\n",
        model.design_name
    );
    out.push_str(&format!(
        "#define LLG_MODEL_VALUE_ABI {}\n",
        config.backend.abi()
    ));
    out.push_str(&format!(
        "#define LLG_MODEL_VALUE_BACKEND {}\n#define LLG_MODEL_COMPACT_KERNELS {}\n",
        config.backend.selector(),
        config.kernel.selector()
    ));
    out.push_str("#define LLG_MODEL_PROCESS_ABI 3\n");
    if model.waveform {
        out.push_str("#define LLG_WAVEFORM 1\n");
        // The model build reads this line: the per-delta dump mode links its
        // own runtime archive (`sim::build`).
        if model.wave_deltas {
            out.push_str("#define LLG_WAVE_DELTAS 1\n");
        }
    }
    // The model build reads this header line: a catalog holds hundreds of
    // thousands of pointers, which a position-independent executable
    // relocates at every start (`sim::build`).
    if model.vpi_catalog {
        out.push_str("#define LLG_VPI_CATALOG 1\n");
    }
    out.push_str("#include \"llg_rt.h\"\n");
    out.push_str("#if LLG_MODEL_PROCESS_ABI != LLG_PROCESS_ABI_VERSION\n#error \"generated model process ABI does not match llg_rt.h\"\n#endif\n");
    out.push_str("_Static_assert(LLG_MODEL_VALUE_BACKEND == LLG_SV4_USE_GMP, \"regenerate model: incompatible value backend\");\n_Static_assert(LLG_MODEL_COMPACT_KERNELS == LLG_SV4_GMP_KERNELS, \"regenerate model: incompatible compact kernels\");\n");
    out.push_str("#include \"llg_random.h\"\n");
    out.push_str("#include \"llg_vpi.h\"\n");
    out.push_str("_Static_assert(LLG_MODEL_VALUE_ABI == LLG_VALUE_ABI_VERSION, \"regenerate model: incompatible value ownership ABI\");\n");
    out.push_str(&format!("#if UINTPTR_MAX == UINT64_MAX\n_Static_assert(sizeof(sv4_t) == {} && _Alignof(sv4_t) == 8, \"selected packed descriptor layout mismatch\");\n#endif\n", config.backend.descriptor_bytes()));
    // Fixed-array sorting shares the container sort workspace, so every model
    // declares the always-linked container runtime.
    out.push_str("#include \"llg_container.h\"\n");
    out.push_str("#include \"llg_string.h\"\n");
    let uses_dpi = model
        .funcs
        .iter()
        .any(|func| func.dpi_import().is_some() || func.dpi_export().is_some());
    if uses_dpi {
        // DPI code is linked into the simulator executable, never imported
        // from a DLL; without these svdpi.h marks its declarations
        // __declspec(dllimport) on Windows toolchains, which GCC and MSVC
        // report as ignored on its typedefs.
        out.push_str(
            "#define DPI_PROTOTYPES\n#define XXTERN DPI_EXTERN\n#define EETERN DPI_EXTERN\n#include \"svdpi.h\"\n",
        );
    }
    if model.waveform {
        out.push_str("#include \"llg_wave.h\"\n");
    }
    out.push_str(
        "\n#include <stdio.h>\n#include <stdlib.h>\n#include <math.h>\n#include <string.h>\n\n",
    );
    let constant_declarations_at = out.len();
    let mut entries = BTreeSet::new();
    let subroutines = model
        .funcs
        .iter()
        .map(|function| function.c_name.as_str())
        .collect::<HashSet<_>>();
    for artifact in coroutine_functions
        .values()
        .chain(recursive_functions.values())
        .chain(coroutine_branches.values())
        .chain(coroutine_processes.iter().filter_map(Option::as_ref))
    {
        let entry = artifact
            .desc_name
            .strip_suffix("_desc")
            .ok_or_else(|| format!("invalid coroutine descriptor name {}", artifact.desc_name))?;
        if artifact.shared_entry.is_none() && entries.insert(entry) {
            let unused = if subroutines.contains(entry) {
                "LLG_MAYBE_UNUSED "
            } else {
                ""
            };
            out.push_str(&format!(
                "static {unused}llg_co_status_t {entry}(llg_co_frame_t* co, llg_co_chain_t* ch);\n"
            ));
        }
        if class_descs.contains_key(&artifact.owner) {
            continue;
        }
        out.push_str(&format!(
            "static const llg_co_desc_t {}{};\n",
            artifact.desc_name,
            desc_attributes(&unreferenced_descs, &artifact.desc_name)
        ));
    }
    render_virtual_interface_storage_type(model, &mut out);
    for frame_type in &frame_types {
        out.push_str(&frame_type.typedef);
        if frame_type.root {
            out.push_str(&format!("LLG_CO_ROOT_FRAME_OK({});\n", frame_type.name));
        }
        if frame_type.anchored {
            out.push_str(&format!("LLG_CO_ANCHORED_OK({});\n", frame_type.name));
        }
    }
    // Shared root frames are declared with the records below, after model storage.
    let mut coroutine_metadata = String::new();
    for &index in execution.analysis().callee_first_functions() {
        let artifact = &coroutine_functions[&index];
        coroutine_metadata.push_str(&render_coroutine_metadata(
            artifact,
            execution.analysis(),
            model,
            &unreferenced_descs,
            &mut assertions,
        )?);
    }
    for artifact in recursive_functions.values() {
        coroutine_metadata.push_str(&render_coroutine_metadata(
            artifact,
            execution.analysis(),
            model,
            &unreferenced_descs,
            &mut assertions,
        )?);
    }
    coroutine_metadata.push_str(&class_metadata);
    for artifact in coroutine_processes.iter().filter_map(Option::as_ref) {
        if class_descs.contains_key(&artifact.owner) {
            continue;
        }
        coroutine_metadata.push_str(&render_coroutine_metadata(
            artifact,
            execution.analysis(),
            model,
            &unreferenced_descs,
            &mut assertions,
        )?);
    }
    for artifact in coroutine_branches.values() {
        coroutine_metadata.push_str(&render_coroutine_metadata(
            artifact,
            execution.analysis(),
            model,
            &unreferenced_descs,
            &mut assertions,
        )?);
    }
    if !model.classes.is_empty() {
        let frame_maps = render_gc_frame_maps(
            coroutine_functions
                .values()
                .chain(coroutine_processes.iter().filter_map(Option::as_ref))
                .chain(coroutine_branches.values()),
            execution.analysis(),
            &class_descs,
        )?;
        classes::render_gc_register(model, &frame_maps, &mut coroutine_metadata);
    }
    out.push_str("/* signals start all-X; driven by processes and link processes */\n");
    if model.containers.iter().any(|container| {
        matches!(
            container.kind,
            crate::sim::ir::IrContainerKind::Associative {
                key: crate::sim::ir::IrAssocKey::String
            }
        )
    }) {
        out.push_str(super::owned::containers::key_adapters());
    }
    super::owned::native::helpers(&mut out);
    out.push_str(&super::containers::activation_drop_helpers(model));
    // Container storage and descriptor tables precede class layouts, whose
    // constructors create per-object container properties.
    // Activation descriptors are inserted here once the whole model is
    // rendered: storage prepared for a formal that no call instantiates
    // (an uncalled function, or only pattern actuals) leaves its tables
    // unreferenced, and C compilers warn about unused static constants.
    let activation_descriptors_at = out.len();
    let mut activation_descriptors = Vec::new();
    for container in &model.containers {
        let declaration = super::containers::declaration_and_init(container)?.0;
        // A receiver-qualified class property alias (SIM-011) names the
        // object's existing storage; its tables matter only if referenced.
        if (container.activation && container.class_field.is_none()) || container.receiver.is_some()
        {
            if !declaration.is_empty() {
                activation_descriptors
                    .push((format!("{}_llg_value_", container.c_name), declaration));
            }
        } else {
            out.push_str(&declaration);
        }
    }
    // Native type descriptors precede the class constructors, which create
    // record properties from them (SIM-011).
    out.push_str(&super::owned::native_values::native_type_tables(model)?.0);
    render_class_decls(model, &mut out);
    out.push_str(&super::owned::patterns::pattern_tables(model));
    super::owned::udp::tables(model, &mut out);
    super::owned::randomize::tables(model, &mut out);
    super::owned::coverage::tables(model, &mut out);
    super::owned::coverage::assertion_tables(model, &mut out);
    super::owned::coverage::statement_tables(model, &mut out);
    render_signal_decls(model, &mut out);
    // As above: an event array no event control, trigger or wait names leaves
    // its tables unreferenced.
    let event_tables_at = out.len();
    let event_tables = event_array_tables(model);
    render_static_local_decls(model, &mut out);
    super::owned::model::persistent_returns(model, &mut out);
    super::owned::model::vpi_automatic_tables(model, &mut out);
    for object in &model.objects {
        if object.ty.has_change_marker() {
            out.push_str(&format!(
                "static sv4_t {}_llg_dep = SV4_EMPTY;\n",
                object.c_name
            ));
        }
        let ty = match object.ty {
            crate::sim::ir::IrObjectType::String => "llg_string_t",
            crate::sim::ir::IrObjectType::Chandle => "void *",
            crate::sim::ir::IrObjectType::Semaphore => "void *",
            crate::sim::ir::IrObjectType::Process => "llg_process_handle_t *",
        };
        out.push_str(&format!("static {ty} {} = {{0}};\n", object.c_name));
    }
    out.push('\n');
    classes::render_gc_roots(model, &mut out);
    // Arrays start all-X; elements are filled in `main()` (a function call
    // is not a valid static initializer).
    let element_shadows = model
        .arrays
        .iter()
        .enumerate()
        .filter(|(index, _)| model.nba_element_shadowed(*index))
        .map(|(_, array)| array.c_name.as_str())
        .collect::<std::collections::HashSet<_>>();
    for a in model.arrays.iter().filter(|array| array.is_model_storage()) {
        if a.sparse() {
            out.push_str(&format!(
                "llg_fixed_array_t {} = {{0}};\nstatic sv4_t {}_llg_contents_dep = SV4_EMPTY;\n",
                a.c_name, a.c_name
            ));
            continue;
        }
        out.push_str(&format!(
            "{} {}[{}];\n",
            if a.real { "double" } else { "sv4_t" },
            a.c_name,
            a.total
        ));
        out.push_str(&format!(
            "static sv4_t {}_llg_contents_dep = SV4_EMPTY;\n\
             static sv4_t {}_llg_element_deps[{}];\n",
            a.c_name, a.c_name, a.total
        ));
        if element_shadows.contains(&a.c_name.as_str()) {
            // All zero: an entry takes its target at its cell's first update.
            out.push_str(&format!(
                "static llg_nba_shadow_t {}[{}];\n",
                storage::nba_shadow_name(&a.c_name),
                a.total
            ));
        }
        if a.sampled_image {
            // Runtime-owned Preponed cells, set by llg_model_assertions_init.
            out.push_str(&format!(
                "static const {}* {};\n",
                if a.real { "double" } else { "sv4_t" },
                a.sampled_image_name()
            ));
        }
    }
    for (array_index, array) in model.arrays.iter().enumerate() {
        for (index, signal) in &array.net_elements {
            let signal = &model.signals[*signal];
            let name = format!("llg_array_net_{array_index}_{index}");
            let bindings = if let Some((group, slot)) = signal.net_driver {
                (0..array.elem_width)
                    .map(|bit| crate::sim::ir::IrNetAliasBinding {
                        group,
                        slot,
                        signal_bit: bit,
                        group_bit: bit,
                    })
                    .collect::<Vec<_>>()
            } else {
                signal.net_alias.clone()
            };
            let (parts, part_count) = storage::render_alias_parts(model, &bindings);
            out.push_str(&format!(
                "static const llg_net_alias_part_t {name}_parts[] = {{ {parts} }};\n"
            ));
            out.push_str(&format!("static llg_net_alias_t {name} = {{ .storage = &{}[{index}], .width = {}, .is_signed = {}, .parts = {name}_parts, .n_parts = {}, .publication_target = &{}[{index}] }};\n",
                array.c_name, array.elem_width, u8::from(array.signed), part_count, array.c_name));
        }
    }
    for container in model
        .containers
        .iter()
        .filter(|container| container.is_global_storage())
    {
        out.push_str(&format!(
            "static sv4_t {}_llg_contents_dep = SV4_EMPTY;\n\
             static sv4_t {}_llg_shape_dep = SV4_EMPTY;\n",
            container.c_name, container.c_name
        ));
    }
    out.push('\n');
    render_virtual_interface_runtime(model, &mut out);
    if model.waveform {
        out.push_str(
            "static uint64_t llg_wave_final_time;\n\
             static void llg_wave_capture_final_time(void) {\n\
             \x20   llg_wave_final_time = llg_time();\n\
             \x20   return;\n\
             }\n\n",
        );
    }
    // Functions/tasks become static C functions (prototypes first so bodies
    // may call each other regardless of declaration order), emitted before
    // any process code references them.
    if uses_dpi {
        out.push_str(dpi_helpers());
    }
    if model.funcs.iter().any(|f| f.rand_feed.is_some()) {
        out.push_str(RAND_FEED_COVER);
    }
    for (index, f) in model.funcs.iter().enumerate() {
        if super::owned::model::inline_template(f) {
            continue;
        }
        if execution.analysis().is_coroutine_function(index) {
            // A suspendable DPI-C import shim still calls its foreign
            // function (ADV-018).
            if f.dpi_import().is_some() {
                out.push_str(
                    &dpi_external_prototype(f)
                        .map_err(|error| locate_at_origin(f.origin(), error))?,
                );
            }
        } else {
            out.push_str(&func_prototype(f).map_err(|error| locate_at_origin(f.origin(), error))?);
        }
        if f.rand_feed.is_some() {
            // Callers size their temporary scope with it (`rand_feed_temps`);
            // a feed in coroutine form uses none of theirs.
            out.push_str(&format!(
                "enum {{ {} = {} }};\n",
                rand_feed_temps(f),
                feed_temps.get(&index).copied().unwrap_or(0)
            ));
        }
    }
    out.push_str(&render_dpi_declarations(model)?);
    out.push_str(&net_tables.declarations);
    // The VPI catalog points at signal, array, static-local and net storage,
    // so it follows every storage declaration.
    let udp_puts = render_vpi_metadata(
        model,
        &udp_put_sites(model, &coroutine_processes, &sharing.spawns),
        &mut out,
    );
    render_vpi_compile_calls(model, &mut out);
    render_vpi_builtin_calls(model, &mut out);
    // After the signal storage the FSM parts point at.
    super::owned::coverage::fsm_tables(model, &mut out);
    super::owned::coverage::toggle_tables(model, &mut out);
    out.push_str(&sharing.declarations);
    out.push_str(&sharing.prototypes);
    out.push_str(&coroutine_metadata);
    // After the descriptors and instance records its entries name.
    out.push_str(&udp_puts);
    let dispatch = execution.analysis().virtual_dispatch();
    render_virtual_dispatch_prototypes(model, dispatch, &mut out);
    render_virtual_interface_call_prototypes(model, &mut out);
    render_virtual_dispatch_bodies(
        model,
        dispatch,
        |function| execution.analysis().is_coroutine_function(function),
        &mut out,
    );
    recursion::render_arena_dispatch(
        execution,
        &recursive_functions,
        &coroutine_functions,
        &mut out,
    );
    for (index, f) in model.funcs.iter().enumerate() {
        if super::owned::model::inline_template(f) {
            continue;
        }
        for (helper, pre) in f.pre_fns.iter().enumerate() {
            let owner = CoroutineId::FunctionBranch {
                function: index,
                helper,
            };
            if let Some(artifact) = coroutine_branches.get_mut(&owner) {
                out.push_str(&std::mem::take(&mut artifact.source));
            } else {
                out.push_str(
                    &super::owned::model::pre_function(&ctx, pre, Some(f), &names)
                        .map_err(|error| locate_at_origin(f.origin(), error))?,
                );
            }
        }
        if let Some(artifact) = coroutine_functions.get_mut(&index) {
            out.push_str(&std::mem::take(&mut artifact.source));
        } else if let Some(artifact) = recursive_functions.get_mut(&index) {
            out.push_str(&std::mem::take(&mut artifact.source));
        } else {
            let source = plain_functions
                .remove(&index)
                .ok_or_else(|| format!("missing rendered function {}", f.c_name))?;
            out.push_str(&source);
        }
    }
    render_virtual_interface_call_bodies(
        model,
        |function| execution.analysis().is_coroutine_function(function),
        &mut out,
    );
    out.push_str(&render_dpi_export_bodies(model, |function| {
        coroutine_functions
            .get(&function)
            .map(|artifact| artifact.frame_type.clone())
    })?);
    // Three passes lower comb drivers, links, then always/initial processes,
    // so every comb process, link, and process runs at t=0 in that order;
    // push order equals spawn order.
    for (index, executable) in execution.processes().iter().enumerate() {
        let p = &model.processes[executable.semantic_process];
        for (helper, pre) in p.pre_fns.iter().enumerate() {
            let owner = CoroutineId::ProcessBranch {
                process: executable.semantic_process,
                helper,
            };
            if let Some(artifact) = coroutine_branches.get_mut(&owner) {
                out.push_str(&std::mem::take(&mut artifact.source));
            } else {
                out.push_str(
                    &super::owned::model::pre_function(&ctx, pre, None, &names)
                        .map_err(|error| locate_at_origin(p.origin(), error))?,
                );
            }
        }
        if member_processes[index] {
            // A member function no shared body replaced.
            if let Some(source) = evaluators.remove(&p.c_name) {
                out.push_str(&source);
            }
        } else if let Some(artifact) = &mut coroutine_processes[index] {
            out.push_str(&std::mem::take(&mut artifact.source));
        } else {
            out.push_str(&super::owned::model::process(&ctx, p, executable, &names)?);
        }
    }
    // Evaluators no shared body replaced, in set order.
    let evaluator_names = (0..model.module_paths().len())
        .map(|index| format!("llg_path_set_{index}__conditions"))
        .chain(
            (0..model.timing_checks().len())
                .map(|index| format!("llg_timing_set_{index}__conditions")),
        )
        .chain((0..model.redrives.len()).map(super::owned::model::redrive_function));
    for name in evaluator_names {
        if let Some(source) = evaluators.remove(&name) {
            out.push_str(&source);
        }
    }
    let redrive_processes = redrive_process_rows(
        execution,
        redrive_drivers,
        &coroutine_processes,
        &sharing.spawns,
        &members,
    );
    // Every body has been moved into the model text; release the artifacts
    // and their frame layouts before the remaining sections and the
    // identifier pass.
    drop((
        coroutine_functions,
        recursive_functions,
        coroutine_processes,
        coroutine_branches,
        plain_functions,
    ));
    out.push_str(&sharing.bodies);
    if !members.is_empty() {
        members.render(execution, &sharing.evaluators, &mut out);
    }
    out.push_str(&super::owned::assertions::callbacks(&ctx)?);
    // The registrations read the finished record of sampled reads, so they
    // are rendered after the storage lifecycle, whose initializers are the
    // last rendered code, and stand before it.
    let registrations_at = out.len();
    super::owned::model::storage_lifecycle(
        &ctx,
        execution.analysis().virtual_dispatch(),
        &sharing.evaluators,
        &mut out,
    )?;
    out.insert_str(
        registrations_at,
        &super::owned::assertions::registrations(model, &sampled_reads)?,
    );
    let registered = sampled_reads.signals().len();
    let redrives = super::owned::model::redrive_tables(
        model,
        &sharing.evaluators,
        &redrive_processes,
        &mut out,
    );
    out.push_str(&constants.lifecycle());
    let start = super::owned::model::main(execution, &sharing.spawns, &members, redrives)?;
    let unobserved = unobserved_contents(model, &out, &start);
    out.push_str(&unobserved);
    unobserved_real_columns(model, &mut out, &start);
    out.push_str(&start);
    // Code rendered after the registrations must not read a sampled value
    // of its own: the run would stop at that read (SIM-010).
    if sampled_reads.signals().len() != registered {
        return Err("a sampled read was rendered after the sampled registrations".to_owned());
    }
    let referenced = referenced_descriptor_tables(&out, &event_tables);
    out.insert_str(event_tables_at, &referenced);
    let referenced = referenced_descriptor_tables(&out, &activation_descriptors);
    out.insert_str(activation_descriptors_at, &referenced);
    out.insert_str(constant_declarations_at, &constants.declarations());
    let external = model
        .funcs
        .iter()
        .filter_map(|function| {
            function
                .dpi_import()
                .map(|dpi| dpi.c_name())
                .or_else(|| function.dpi_export().map(|export| export.c_name()))
        })
        .collect::<BTreeSet<_>>();
    drop(assemble_stage);
    let _identifiers_stage = crate::profile::Stage::new("render.identifiers");
    Ok(bound_identifiers(out, &external))
}

/// The descriptor tables in `tables` (each with the identifier prefix of its
/// names) that `rendered` references. `rendered` excludes the tables, so any
/// occurrence of one of a table's names is a use.
fn referenced_descriptor_tables<'a>(rendered: &str, tables: &'a [(String, String)]) -> String {
    if tables.is_empty() {
        return String::new();
    }
    let names = |table: &'a (String, String)| {
        let (prefix, declaration) = table;
        identifiers_anywhere(declaration, prefix.len())
            .filter(|name| name.starts_with(prefix.as_str()))
    };
    let declared = tables.iter().flat_map(names).collect::<HashSet<_>>();
    let filter = declared.iter().copied().collect::<NameFilter>();
    let shortest = declared.iter().map(|name| name.len()).min().unwrap_or(1);
    let used = identifiers_anywhere(rendered, shortest)
        .filter(|name| filter.may_hold(name) && declared.contains(name))
        .collect::<HashSet<_>>();
    tables
        .iter()
        .filter(|table| names(table).any(|name| used.contains(name)))
        .map(|(_, declaration)| declaration.as_str())
        .collect()
}

/// The definition of `llg_model_unobserved_contents`, which every model with
/// descriptor arrays calls at start. A write to a cell publishes its array's
/// contents marker through the whole scheduler, so it clears the marker of
/// each array no rendered text reads. The marker is a file-scope static, so
/// the runtime can only learn its address from `model.c`: a name that appears
/// only in its [`CONTENTS_MARKER_STORAGE_MENTIONS`] storage lines has no
/// reader. Any other mention keeps the marker, however it was rendered.
fn unobserved_contents(model: &IrModel, rendered: &str, start: &str) -> String {
    let arrays = || {
        model
            .arrays
            .iter()
            .filter(|array| array.is_model_storage() && array.sparse())
    };
    if arrays().next().is_none() {
        return String::new();
    }
    let mut mentions = HashMap::<&str, usize>::new();
    for name in [rendered, start]
        .into_iter()
        .flat_map(|text| identifiers_anywhere(text, CONTENTS_MARKER.len()))
    {
        if let Some(array) = name.strip_suffix(CONTENTS_MARKER) {
            *mentions.entry(array).or_default() += 1;
        }
    }
    let clears = arrays()
        .filter(|array| {
            mentions.get(array.c_name.as_str()).copied() == Some(CONTENTS_MARKER_STORAGE_MENTIONS)
        })
        .map(|array| format!("    llg_fixed_array_unobserved(&{});\n", array.c_name))
        .collect::<String>();
    let sampled = arrays()
        .filter(|array| {
            rendered.contains(&format!("llg_fixed_array_sampled_peek(&{},", array.c_name))
        })
        .map(|array| format!("    llg_fixed_array_sampled(&{});\n", array.c_name))
        .collect::<String>();
    format!("static void llg_model_unobserved_contents(void) {{\n{clears}{sampled}}}\n\n")
}

/// The end of the name of an array's contents marker.
const CONTENTS_MARKER: &str = "_llg_contents_dep";
/// The end of the name of the change markers of a `real` array's elements.
const ELEMENT_MARKERS: &str = "_llg_element_deps";

/// Declaration, default, `llg_fixed_array_init` argument and destruction.
const CONTENTS_MARKER_STORAGE_MENTIONS: usize = 4;

/// Drop the change markers of `real` record columns that nothing reads. Every
/// cell has one marker and two dependency bindings, which cost twenty times
/// the double itself and which no write needs when no process or observer
/// names them. As in [`unobserved_contents`], a name that appears only in its
/// [`REAL_COLUMN_MARKER_MENTIONS`] storage lines has no reader.
fn unobserved_real_columns(model: &IrModel, rendered: &mut String, start: &str) {
    let columns = || {
        model.arrays.iter().filter(|array| {
            array.real
                && array.is_model_storage()
                && array.cell_names == crate::sim::ir::IrCellNames::RecordLeaf
        })
    };
    if columns().next().is_none() {
        return;
    }
    let mut mentions = HashMap::<String, usize>::new();
    let shortest = CONTENTS_MARKER.len().min(ELEMENT_MARKERS.len());
    for name in [&**rendered, start]
        .into_iter()
        .flat_map(|text| identifiers_anywhere(text, shortest))
    {
        if name.ends_with(CONTENTS_MARKER) || name.ends_with(ELEMENT_MARKERS) {
            *mentions.entry(name.to_owned()).or_default() += 1;
        }
    }
    let unread = |marker: String| {
        mentions.get(&marker).copied().unwrap_or_default() == REAL_COLUMN_MARKER_MENTIONS
    };
    let mut lines = Vec::new();
    for array in columns() {
        let name = &array.c_name;
        if unread(format!("{name}{ELEMENT_MARKERS}")) {
            lines.push(format!(
                "static sv4_t {name}_llg_element_deps[{}];\n",
                array.total
            ));
            lines.push(format!(
                "    sv4_from_u64_to(&{name}_llg_element_deps[_i], 0, 1, 0);\n"
            ));
            lines.push(format!(
                "    llg_dependency_bind_real(&{name}[_i], &{name}_llg_element_deps[_i]);\n"
            ));
            lines.push(format!("    sv4_destroy(&{name}_llg_element_deps[_i]);\n"));
        }
        if unread(format!("{name}{CONTENTS_MARKER}")) {
            lines.push(format!(
                "    llg_dependency_bind_real(&{name}[_i], &{name}_llg_contents_dep);\n"
            ));
        }
    }
    for line in lines {
        *rendered = rendered.replacen(&line, "", 1);
    }
}

/// Declaration, default, dependency binding and destruction.
const REAL_COLUMN_MARKER_MENTIONS: usize = 4;

#[cfg(test)]
mod tests;
