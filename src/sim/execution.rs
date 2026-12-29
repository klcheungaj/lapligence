//! Event, scheduling, and executable simulator IR.
//!
//! This model owns process operations after semantic lowering. Process
//! wrapper control is explicit in blocks and terminators; the C backend does
//! not infer scheduling from source process kinds.

mod analysis;
mod combinational;
mod domain_skip;
mod domains;
mod effects;
mod fusion;
mod member_dependencies;
mod member_functions;
mod recursion;

pub use analysis::{
    CallMechanism, CoroutineId, ExecutionAnalysis, ExecutionAnalysisError,
    ExecutionAnalysisOptions, OperationPath, OperationPathElement, SuspensionOperation,
    SuspensionSite, DEFAULT_EMBED_LIMIT, DEFAULT_POLL_DEPTH_MAX,
};

pub use combinational::{CombinationalOrder, MemberEvaluation};
pub use domains::ClockDomains;
pub(in crate::sim) use effects::{EffectSummaries, NestedEffects};
pub use fusion::{Kept, MemberCensus, MemberFusion, Outcome};
pub use member_functions::MemberFunctions;

use std::collections::{BTreeSet, HashSet};

use effects::{is_context_import, EffectSet};

use crate::sim::ir::{
    IrArrayQueryTarget, IrCallArg, IrChandleExpr, IrContainerExpr, IrContainerStmt, IrDependency,
    IrDisplayArg, IrEventRef, IrExpr, IrExprKind, IrInsideArray, IrInsideItem, IrJumpStateOp,
    IrLhs, IrMailboxExpr, IrMailboxValue, IrMemoryImage, IrMemoryStorage, IrModel, IrObjectQuery,
    IrObjectStmt, IrShape, IrStmt, IrStochasticStmt, IrStreamSelector, IrStreamTarget,
    IrStringExpr, IrStringInsideItem, IrSysFunc, IrValidationError, IrWaitSrc, VirtualDispatch,
};
use crate::sim::semantic::{ExtensionRef, Origin};

/// IEEE scheduling regions represented at the executable boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScheduleRegion {
    Preponed,
    PreponedPli,
    PreActivePli,
    Active,
    Inactive,
    PreNbaPli,
    PreNba,
    NonblockingAssign,
    PostNba,
    PostNbaPli,
    PreObservedPli,
    PreObserved,
    Observed,
    PostObserved,
    PostObservedPli,
    Reactive,
    ReInactive,
    PreReNbaPli,
    PreReNba,
    ReNonblockingAssign,
    PostReNba,
    PostReNbaPli,
    PrePostponedPli,
    PrePostponed,
    Postponed,
    PostponedPli,
}

impl ScheduleRegion {
    /// Every region in declaration order.
    pub(crate) const ALL: [Self; 26] = [
        Self::Preponed,
        Self::PreponedPli,
        Self::PreActivePli,
        Self::Active,
        Self::Inactive,
        Self::PreNbaPli,
        Self::PreNba,
        Self::NonblockingAssign,
        Self::PostNba,
        Self::PostNbaPli,
        Self::PreObservedPli,
        Self::PreObserved,
        Self::Observed,
        Self::PostObserved,
        Self::PostObservedPli,
        Self::Reactive,
        Self::ReInactive,
        Self::PreReNbaPli,
        Self::PreReNba,
        Self::ReNonblockingAssign,
        Self::PostReNba,
        Self::PostReNbaPli,
        Self::PrePostponedPli,
        Self::PrePostponed,
        Self::Postponed,
        Self::PostponedPli,
    ];

    pub fn runtime_symbol(self) -> &'static str {
        match self {
            Self::Preponed => "LLG_REGION_PREPONED",
            Self::PreponedPli => "LLG_REGION_PREPONED_PLI",
            Self::PreActivePli => "LLG_REGION_PRE_ACTIVE_PLI",
            Self::Active => "LLG_REGION_ACTIVE",
            Self::Inactive => "LLG_REGION_INACTIVE",
            Self::PreNbaPli => "LLG_REGION_PRE_NBA_PLI",
            Self::PreNba => "LLG_REGION_PRE_NBA",
            Self::NonblockingAssign => "LLG_REGION_NBA",
            Self::PostNba => "LLG_REGION_POST_NBA",
            Self::PostNbaPli => "LLG_REGION_POST_NBA_PLI",
            Self::PreObservedPli => "LLG_REGION_PRE_OBSERVED_PLI",
            Self::PreObserved => "LLG_REGION_PRE_OBSERVED",
            Self::Observed => "LLG_REGION_OBSERVED",
            Self::PostObserved => "LLG_REGION_POST_OBSERVED",
            Self::PostObservedPli => "LLG_REGION_POST_OBSERVED_PLI",
            Self::Reactive => "LLG_REGION_REACTIVE",
            Self::ReInactive => "LLG_REGION_RE_INACTIVE",
            Self::PreReNbaPli => "LLG_REGION_PRE_RE_NBA_PLI",
            Self::PreReNba => "LLG_REGION_PRE_RE_NBA",
            Self::ReNonblockingAssign => "LLG_REGION_RE_NBA",
            Self::PostReNba => "LLG_REGION_POST_RE_NBA",
            Self::PostReNbaPli => "LLG_REGION_POST_RE_NBA_PLI",
            Self::PrePostponedPli => "LLG_REGION_PRE_POSTPONED_PLI",
            Self::PrePostponed => "LLG_REGION_PRE_POSTPONED",
            Self::Postponed => "LLG_REGION_POSTPONED",
            Self::PostponedPli => "LLG_REGION_POSTPONED_PLI",
        }
    }

    pub fn is_read_only(self) -> bool {
        matches!(
            self,
            Self::Preponed
                | Self::PreponedPli
                | Self::PreObservedPli
                | Self::PreObserved
                | Self::Observed
                | Self::PostObserved
                | Self::PostObservedPli
                | Self::Postponed
                | Self::PostponedPli
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TriggerPlan {
    Signals(Vec<IrDependency>),
    /// A wait instruction inside the block controls resumption.
    BodyControlled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ExecutionEffect {
    ImmediateStore,
    EnqueueUpdate(ScheduleRegion),
    Suspend,
    Terminate,
    Trigger,
    Spawn,
    RuntimeService,
    /// May disable a named activation synchronously (`disable` of a block or
    /// task, directly or in a callee). Together with resume points these are
    /// the only places where an active process's activations can become
    /// cancelled, so cancellation checks are emitted only after them.
    Disable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecutionTerminator {
    Complete,
    Jump {
        target: usize,
    },
    Suspend {
        trigger: TriggerPlan,
        resume: usize,
        region: ScheduleRegion,
    },
}

/// Executable basic block. Operations are owned rather than borrowed from a
/// parallel representation, so optimization and emission see one authority.
#[derive(Clone, Debug, PartialEq)]
pub struct ExecutionBlock {
    pub operations: Vec<IrStmt>,
    pub terminator: ExecutionTerminator,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExecutionProcess {
    pub semantic_process: usize,
    pub origin: Origin,
    pub extensions: Vec<ExtensionRef>,
    pub entry: usize,
    pub blocks: Vec<ExecutionBlock>,
    pub effects: Vec<ExecutionEffect>,
    pub region: ScheduleRegion,
}

impl ExecutionProcess {
    /// Release the typed operations once a consumer that visits each process
    /// once (C emission) no longer needs them. The model no longer validates
    /// afterwards, so only an owner that drops it after that pass may call
    /// this; the process shell, region and analysis remain.
    pub(crate) fn release_operations(&mut self) {
        self.blocks = Vec::new();
    }
}

/// Complete executable model consumed by optimization and C emission.
#[derive(Clone, Debug)]
pub struct ExecutionModel {
    ir: IrModel,
    processes: Vec<ExecutionProcess>,
    analysis: ExecutionAnalysis,
    /// Taken from the lowered processes: optimization changes neither the
    /// processes' wake behaviour nor their indices, so both optimizer modes
    /// run the members in one order.
    combinational: CombinationalOrder,
    /// Taken from the lowered processes like `combinational`.
    domains: ClockDomains,
    /// Taken from the processes' operations whenever their effects are.
    member_functions: MemberFunctions,
}

impl ExecutionModel {
    /// Move typed process operations out of semantic lowering storage and
    /// form explicit entry/resume blocks.
    pub fn lower(ir: IrModel) -> Result<Self, IrValidationError> {
        Self::lower_with_options(ir, ExecutionAnalysisOptions::default())
    }

    /// Lower with explicit stackless-coroutine analysis tunables.
    pub fn lower_with_options(
        mut ir: IrModel,
        options: ExecutionAnalysisOptions,
    ) -> Result<Self, IrValidationError> {
        ir.validate()?;
        let (mut processes, summaries) = build_processes(&mut ir);
        let combinational = CombinationalOrder::of(&ir, &processes, |operations| {
            let mut effects = EffectSet::default();
            let mut visited_calls = CallVisits::summarized_stateless_calls(&summaries);
            collect_effects(&ir, operations, &mut effects, &mut visited_calls);
            effects.into_vec()
        });
        let domains = ClockDomains::of(&ir, &processes, |statement, reach| {
            let mut effects = EffectSet::default();
            let mut visited_calls = CallVisits::summarized_stateless_calls(&summaries);
            match reach {
                domains::Reach::Statement => collect_effects(
                    &ir,
                    std::slice::from_ref(statement),
                    &mut effects,
                    &mut visited_calls,
                ),
                domains::Reach::Expressions => collect_statement_expression_effects(
                    &ir,
                    statement,
                    &mut effects,
                    &mut visited_calls,
                ),
            }
            effects.into_vec()
        });
        domains::wait_on_first_copies(&ir, &mut processes, &domains, &combinational);
        let analysis = ExecutionAnalysis::analyze_summarized(
            &ir,
            &processes,
            options,
            &BTreeSet::new(),
            summaries,
        )
        .map_err(analysis_validation_error)?;
        let member_functions = MemberFunctions::of(&ir, &processes, &domains, &combinational);
        let model = Self {
            ir,
            processes,
            analysis,
            combinational,
            domains,
            member_functions,
        };
        model.validate_operations()?;
        Ok(model)
    }

    pub fn design_name(&self) -> &str {
        self.ir.design_name()
    }

    pub fn processes(&self) -> &[ExecutionProcess] {
        &self.processes
    }

    pub fn analysis(&self) -> &ExecutionAnalysis {
        &self.analysis
    }

    /// The combinational members and their evaluation order.
    pub fn combinational(&self) -> &CombinationalOrder {
        &self.combinational
    }

    /// The members of clock domains.
    pub fn domains(&self) -> &ClockDomains {
        &self.domains
    }

    /// Find the clock domain members whose idle turns may be skipped
    /// (`OptConfig::skip_idle`, `execution/domain_skip.rs`), on the operations
    /// the model runs.
    pub(crate) fn mark_skippable_members(&mut self) {
        let skips = domain_skip::skippable(&mut self.ir, &mut self.processes, &self.domains);
        self.domains.set_skips(skips);
    }

    /// Drop the dependencies combinational members' evaluations do not read
    /// (`execution/member_dependencies.rs`), on the operations the model runs.
    pub(crate) fn prune_member_dependencies(&mut self) {
        member_dependencies::prune(&mut self.ir, &mut self.processes, &self.combinational);
    }

    /// The functions only members run.
    pub fn member_functions(&self) -> &MemberFunctions {
        &self.member_functions
    }

    /// Recompute coroutine mechanisms after frame sizing selects arena callees.
    pub fn reanalyze_with_forced_arena_callees(
        &mut self,
        forced_arena_callees: &BTreeSet<usize>,
    ) -> Result<(), IrValidationError> {
        self.analysis = ExecutionAnalysis::analyze_with(
            &self.ir,
            &self.processes,
            self.analysis.options(),
            forced_arena_callees,
        )
        .map_err(analysis_validation_error)?;
        self.validate_operations()
    }

    /// Release the typed operations of one process (see
    /// [`ExecutionProcess::release_operations`]).
    #[cfg(test)]
    pub(crate) fn release_process_operations(&mut self, index: usize) {
        if let Some(process) = self.processes.get_mut(index) {
            process.release_operations();
        }
    }

    /// The IR and analysis with mutable executable processes, so a renderer
    /// can keep indexes of the IR while it releases each rendered body.
    pub(crate) fn emission_parts(
        &mut self,
    ) -> (
        &IrModel,
        &mut [ExecutionProcess],
        &ExecutionAnalysis,
        &CombinationalOrder,
        &ClockDomains,
    ) {
        (
            &self.ir,
            &mut self.processes,
            &self.analysis,
            &self.combinational,
            &self.domains,
        )
    }

    pub fn packed_capacity(&self) -> Result<u128, IrValidationError> {
        let mut capacity = self.ir.packed_capacity()?;
        for process in &self.processes {
            for block in &process.blocks {
                for operation in &block.operations {
                    capacity = capacity.max(self.ir.statement_capacity(operation, None)?);
                }
            }
        }
        Ok(capacity)
    }

    pub(crate) fn ir(&self) -> &IrModel {
        &self.ir
    }

    pub(crate) fn optimization_parts(&mut self) -> (&mut IrModel, &mut [ExecutionProcess]) {
        (&mut self.ir, &mut self.processes)
    }

    /// The model, its processes and its clock domains, for decisions that read what the
    /// processes and the domains' read sets name.
    pub(crate) fn storage_parts(&mut self) -> (&mut IrModel, &[ExecutionProcess], &ClockDomains) {
        (&mut self.ir, &self.processes, &self.domains)
    }

    pub(crate) fn refresh_effects(&mut self) -> Result<(), IrValidationError> {
        let ir = &self.ir;
        let summaries = EffectSummaries::new(ir);
        for process in &mut self.processes {
            process.effects = effects_for_blocks(ir, &summaries, &process.blocks);
        }
        self.analysis = ExecutionAnalysis::analyze_summarized(
            ir,
            &self.processes,
            self.analysis.options(),
            self.analysis.forced_arena_callees(),
            summaries,
        )
        .map_err(analysis_validation_error)?;
        self.member_functions = MemberFunctions::of(
            &self.ir,
            &self.processes,
            &self.domains,
            &self.combinational,
        );
        self.validate_operations()
    }

    /// Validate the model, including that its effect summaries and analysis
    /// are those of its operations.
    pub fn validate(&self) -> Result<(), IrValidationError> {
        self.validate_operations()?;
        let summaries = EffectSummaries::new(&self.ir);
        for (index, process) in self.processes.iter().enumerate() {
            if process.effects != effects_for_blocks(&self.ir, &summaries, &process.blocks) {
                return Err(IrValidationError::new(
                    format!("execution.processes[{index}].effects"),
                    "effect summary does not match executable operations and terminators",
                ));
            }
        }
        let analysis = ExecutionAnalysis::analyze_summarized(
            &self.ir,
            &self.processes,
            self.analysis.options(),
            self.analysis.forced_arena_callees(),
            summaries,
        )
        .map_err(analysis_validation_error)?;
        if self.analysis != analysis {
            return Err(IrValidationError::new(
                "execution.analysis",
                "coroutine analysis does not match executable operations",
            ));
        }
        Ok(())
    }

    /// Validate everything but the results just derived from the operations:
    /// the process effects and the analysis.
    fn validate_operations(&self) -> Result<(), IrValidationError> {
        self.ir.validate()?;
        if self.processes.len() != self.ir.processes().len() {
            return Err(IrValidationError::new(
                "execution.processes",
                "execution process count does not match lowered process count",
            ));
        }
        let trigger_storage = TriggerStorage::new(&self.ir);
        for (index, process) in self.processes.iter().enumerate() {
            if process.semantic_process != index || process.entry >= process.blocks.len() {
                return Err(IrValidationError::new(
                    format!("execution.processes[{index}]"),
                    "invalid semantic mapping or entry block",
                ));
            }
            let mut reachable = HashSet::new();
            let mut next = Some(process.entry);
            while let Some(block) = next {
                if block >= process.blocks.len() || !reachable.insert(block) {
                    break;
                }
                next = match &process.blocks[block].terminator {
                    ExecutionTerminator::Complete => None,
                    ExecutionTerminator::Jump { target } => Some(*target),
                    ExecutionTerminator::Suspend { resume, .. } => Some(*resume),
                };
            }
            if reachable.len() != process.blocks.len() {
                return Err(IrValidationError::new(
                    format!("execution.processes[{index}].blocks"),
                    "execution process contains an unreachable block",
                ));
            }

            for (block_index, block) in process.blocks.iter().enumerate() {
                let mut labels = HashSet::new();
                let mut gotos = Vec::new();
                collect_control_labels(&block.operations, &mut labels, &mut gotos)?;
                if let Some(target) = gotos.iter().find(|target| !labels.contains(*target)) {
                    return Err(IrValidationError::new(
                        format!("execution.processes[{index}].blocks[{block_index}]"),
                        format!("goto target `{target}` is not defined in its execution block"),
                    ));
                }
                for (operation_index, operation) in block.operations.iter().enumerate() {
                    self.ir.validate_stmt(operation, None).map_err(|error| {
                        IrValidationError::new(
                            format!(
                                "execution.processes[{index}].blocks[{block_index}].operations[{operation_index}]"
                            ),
                            error.to_string(),
                        )
                    })?;
                }
                let target = match &block.terminator {
                    ExecutionTerminator::Jump { target } => Some(*target),
                    ExecutionTerminator::Suspend { resume, .. } => Some(*resume),
                    ExecutionTerminator::Complete => None,
                };
                if target.is_some_and(|target| target >= process.blocks.len()) {
                    return Err(IrValidationError::new(
                        format!("execution.processes[{index}].blocks[{block_index}]"),
                        "control target is out of bounds",
                    ));
                }
                // Signal-controlled suspensions carry their own target region.
                // Body-controlled waits derive their continuation region from
                // the runtime process region, so neither form is restricted to
                // the launch region here.
                if let ExecutionTerminator::Suspend {
                    trigger: TriggerPlan::Signals(signals),
                    ..
                } = &block.terminator
                {
                    let unique = signals.iter().collect::<HashSet<_>>();
                    if unique.len() != signals.len() {
                        return Err(IrValidationError::new(
                            format!(
                                "execution.processes[{index}].blocks[{block_index}].terminator"
                            ),
                            "trigger dependencies must be unique",
                        ));
                    }
                    if let Some(dependency) = signals
                        .iter()
                        .find(|dependency| !trigger_storage.emits(dependency))
                    {
                        return Err(IrValidationError::new(
                            format!(
                                "execution.processes[{index}].blocks[{block_index}].terminator"
                            ),
                            format!("trigger dependency `{dependency:?}` has no emitted storage"),
                        ));
                    }
                }

                if let ExecutionTerminator::Suspend {
                    trigger: TriggerPlan::BodyControlled,
                    ..
                } = &block.terminator
                {
                    if !statements_have_effect(
                        &self.ir,
                        self.analysis.effects(),
                        &block.operations,
                        ExecutionEffect::Suspend,
                    ) {
                        return Err(IrValidationError::new(
                            format!(
                                "execution.processes[{index}].blocks[{block_index}].terminator"
                            ),
                            "body-controlled suspension requires a suspending operation",
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

fn analysis_validation_error(error: ExecutionAnalysisError) -> IrValidationError {
    IrValidationError::new("execution.analysis", error.to_string())
}

fn collect_control_labels<'a>(
    statements: &'a [IrStmt],
    labels: &mut HashSet<&'a str>,
    gotos: &mut Vec<&'a str>,
) -> Result<(), IrValidationError> {
    for statement in statements {
        let statement = statement.unlocated();
        match statement {
            IrStmt::Label(label) => {
                if label.starts_with("_llg_exec_") || !labels.insert(label) {
                    return Err(IrValidationError::new(
                        "execution.label",
                        format!("duplicate or reserved control label `{label}`"),
                    ));
                }
            }
            IrStmt::Goto(label) => gotos.push(label),
            IrStmt::JumpState(state) => {
                if let IrJumpStateOp::GotoIf { label, .. } = &state.operation {
                    gotos.push(label);
                }
            }
            IrStmt::Block(body)
            | IrStmt::While { body, .. }
            | IrStmt::Repeat { body, .. }
            | IrStmt::Forever { body }
            | IrStmt::WaitCond { body, .. }
            | IrStmt::ActivationScope { body, .. } => {
                collect_control_labels(body, labels, gotos)?;
            }
            IrStmt::If { then_, els, .. } => {
                collect_control_labels(then_, labels, gotos)?;
                if let Some(els) = els {
                    collect_control_labels(els, labels, gotos)?;
                }
            }
            IrStmt::ImmediateAssertion {
                if_true, if_false, ..
            } => {
                if let Some(if_true) = if_true {
                    collect_control_labels(if_true, labels, gotos)?;
                }
                if let Some(if_false) = if_false {
                    collect_control_labels(if_false, labels, gotos)?;
                }
            }
            IrStmt::DeferredImmediateAssertion { .. } => {}
            IrStmt::For {
                init, incr, body, ..
            } => {
                collect_control_labels(init, labels, gotos)?;
                collect_control_labels(incr, labels, gotos)?;
                collect_control_labels(body, labels, gotos)?;
            }
            IrStmt::Case { items, .. } => {
                for item in items {
                    collect_control_labels(item.body(), labels, gotos)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// The storage a signal-controlled trigger may wait on. Names are indexed
/// once per validation, so checking a dependency does not scan every signal.
struct TriggerStorage<'a> {
    ir: &'a IrModel,
    packed: HashSet<&'a str>,
    real: HashSet<&'a str>,
}

impl<'a> TriggerStorage<'a> {
    fn new(ir: &'a IrModel) -> Self {
        let mut packed = HashSet::new();
        let mut real = HashSet::new();
        for signal in ir.signals.iter().filter(|signal| !signal.omit) {
            match signal.ty {
                crate::sim::ir::IrType::Packed { .. } => packed.insert(signal.c_name.as_str()),
                crate::sim::ir::IrType::Real { .. } => real.insert(signal.c_name.as_str()),
            };
        }
        Self { ir, packed, real }
    }

    fn emits(&self, dependency: &IrDependency) -> bool {
        let ir = self.ir;
        match dependency {
            IrDependency::PackedRange { storage, .. } => self.emits(storage),
            IrDependency::Scalar(name) => {
                self.packed.contains(name.as_str())
                    || name
                        .strip_prefix("llg_net_alias_")
                        .and_then(|name| name.strip_suffix(".visible"))
                        .and_then(|index| index.parse::<usize>().ok())
                        .and_then(|index| ir.signals.get(index))
                        .is_some_and(|signal| {
                            !signal.net_alias().is_empty()
                                && !signal.omit
                                && matches!(signal.ty, crate::sim::ir::IrType::Packed { .. })
                        })
            }
            IrDependency::Real(name) => self.real.contains(name.as_str()),
            IrDependency::ArrayElement { array, index } => ir
                .arrays
                .get(*array)
                .is_some_and(|array| *index < array.total),
            IrDependency::ArrayContents(array) => *array < ir.arrays.len(),
            IrDependency::ContainerContents(container)
            | IrDependency::ContainerShape(container) => *container < ir.containers.len(),
            IrDependency::Object(object) => ir
                .objects
                .get(*object)
                .is_some_and(|object| object.ty.has_change_marker()),
            IrDependency::NativeValue(value) => ir
                .native_values
                .get(*value)
                .is_some_and(|value| value.marker),
            // A virtual-interface member is resolved through its handle each
            // time a sensitivity loop arms (SV 9.2.2.2.1, 25.9).
            IrDependency::NativeAccess(name) => {
                ir.native_access(name).is_some_and(|(_, access)| {
                    matches!(
                        access.kind,
                        crate::sim::ir::IrNativeAccessKind::InterfaceMember { .. }
                            | crate::sim::ir::IrNativeAccessKind::InterfaceStorage { .. }
                    )
                })
            }
            // A process-local cell is no static trigger storage.
            IrDependency::SharedCell { .. }
            | IrDependency::SharedNative { .. }
            | IrDependency::RefFormal { .. }
            | IrDependency::NativeRefFormal { .. } => false,
        }
    }
}

fn build_processes(ir: &mut IrModel) -> (Vec<ExecutionProcess>, EffectSummaries) {
    let mut processes = ir
        .processes
        .iter_mut()
        .enumerate()
        .map(|(index, process)| {
            let body = std::mem::take(&mut process.body);
            let blocks = match &process.shape {
                IrShape::RunOnce => vec![ExecutionBlock {
                    operations: body,
                    terminator: ExecutionTerminator::Complete,
                }],
                IrShape::Loop => vec![ExecutionBlock {
                    operations: body,
                    terminator: ExecutionTerminator::Jump { target: 0 },
                }],
                IrShape::SensLoop { reads } => vec![ExecutionBlock {
                    operations: body,
                    terminator: ExecutionTerminator::Suspend {
                        trigger: TriggerPlan::Signals(reads.clone()),
                        resume: 0,
                        region: ScheduleRegion::Active,
                    },
                }],
            };
            ExecutionProcess {
                semantic_process: index,
                origin: process.origin.clone(),
                extensions: Vec::new(),
                entry: 0,
                blocks,
                effects: Vec::new(),
                region: if process.is_program() || process.is_checker() {
                    ScheduleRegion::Reactive
                } else {
                    ScheduleRegion::Active
                },
            }
        })
        .collect::<Vec<_>>();
    let summaries = EffectSummaries::new(ir);
    for process in &mut processes {
        process.effects = effects_for_blocks(ir, &summaries, &process.blocks);
    }
    (processes, summaries)
}

fn effects_for_blocks(
    ir: &IrModel,
    summaries: &EffectSummaries,
    blocks: &[ExecutionBlock],
) -> Vec<ExecutionEffect> {
    let mut effects = EffectSet::default();
    let mut visited_calls = CallVisits::summarized(summaries);
    for (block_index, block) in blocks.iter().enumerate() {
        collect_effects(ir, &block.operations, &mut effects, &mut visited_calls);
        if matches!(&block.terminator, ExecutionTerminator::Suspend { .. }) {
            effects.push(ExecutionEffect::Suspend);
        }
        if matches!(
            &block.terminator,
            ExecutionTerminator::Jump { target }
                | ExecutionTerminator::Suspend { resume: target, .. }
                if *target <= block_index
        ) {
            effects.push(ExecutionEffect::Terminate);
        }
    }
    effects.into_vec()
}

#[cfg(test)]
fn effects_for_statements(ir: &IrModel, statements: &[IrStmt]) -> Vec<ExecutionEffect> {
    let summaries = EffectSummaries::new(ir);
    let mut effects = EffectSet::default();
    collect_effects(
        ir,
        statements,
        &mut effects,
        &mut CallVisits::summarized(&summaries),
    );
    effects.into_vec()
}

/// Whether `effect` is one of the effects of `statements` in the model that
/// `summaries` describes.
pub(in crate::sim) fn statements_have_effect(
    ir: &IrModel,
    summaries: &EffectSummaries,
    statements: &[IrStmt],
    effect: ExecutionEffect,
) -> bool {
    let mut effects = EffectSet::seeking(effect);
    collect_effects(
        ir,
        statements,
        &mut effects,
        &mut CallVisits::summarized(summaries),
    );
    effects.found()
}

/// Effects of a static declaration initializer. A virtual dispatch there
/// takes the union of the effects of every implementation of its slot, the
/// set the dispatch switch selects from, instead of the summary of an unknown
/// callee: an initializer calls functions, and their overrides are functions.
/// A `$stop` in those functions is a stop request, which the runtime holds
/// until the scheduler starts (`llg_rt_request_stop`).
pub(in crate::sim) fn effects_for_initializer(
    ir: &IrModel,
    dispatch: &VirtualDispatch,
    statements: &[IrStmt],
) -> Vec<ExecutionEffect> {
    let mut effects = EffectSet::default();
    let mut visits = CallVisits::new(Callees::Entered {
        dispatch,
        slots: HashSet::new(),
        functions: HashSet::new(),
        pending: Vec::new(),
        draining: false,
    });
    collect_effects(ir, statements, &mut effects, &mut visits);
    effects.into_vec()
}

/// When `function` is a context import, add the effects of every exported
/// subroutine to `effects`.
fn collect_export_effects(
    ir: &IrModel,
    function: usize,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    if !ir.funcs.get(function).is_some_and(is_context_import) {
        return;
    }
    for (export, _) in ir
        .funcs
        .iter()
        .enumerate()
        .filter(|(_, candidate)| candidate.dpi_export().is_some())
    {
        collect_callee_effects(ir, export, false, effects, visited_calls);
    }
}

/// The subprogram(s) one call site may enter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CallTarget {
    /// A statically bound subprogram.
    Static(usize),
    /// Class virtual dispatch through the slot of the named method: any
    /// subprogram with that `virtual_slot` (the method itself without one).
    Virtual(usize),
    /// Virtual-interface dispatch of `(interface, method)`: any instance
    /// implementation of that method.
    Interface(usize, usize),
}

impl CallTarget {
    pub(crate) fn of_call(
        function: usize,
        virtual_dispatch: bool,
        virtual_call: Option<&crate::sim::ir::IrVirtualCall>,
    ) -> Self {
        if let Some(call) = virtual_call {
            Self::Interface(call.interface, call.method)
        } else if virtual_dispatch {
            Self::Virtual(function)
        } else {
            Self::Static(function)
        }
    }

    /// Every subprogram this target may enter, in ascending index order.
    pub(in crate::sim) fn functions(&self, ir: &IrModel, dispatch: &VirtualDispatch) -> Vec<usize> {
        let mut functions = match *self {
            Self::Static(function) => vec![function],
            Self::Virtual(function) => match ir.funcs.get(function).and_then(|f| f.virtual_slot) {
                Some(slot) => dispatch.functions(slot).to_vec(),
                None => vec![function],
            },
            Self::Interface(interface, method) => ir
                .virtual_interfaces
                .get(interface)
                .and_then(|interface| interface.methods.get(method))
                .map(|method| method.instances.iter().flatten().copied().collect())
                .unwrap_or_default(),
        };
        functions.retain(|function| *function < ir.funcs.len());
        functions.sort_unstable();
        functions.dedup();
        functions
    }
}

/// How an effect walk treats the subprograms its statements call.
enum Callees<'a> {
    /// Add the summarized effects of the callee.
    Summarized(&'a EffectSummaries),
    /// Record the call for the summaries, which add the callee's effects.
    Recorded {
        targets: BTreeSet<CallTarget>,
        callees: Vec<usize>,
    },
    /// Enter the body of each callee once. The walk of a static declaration
    /// initializer, which calls only functions: a virtual dispatch enters
    /// every implementation of its slot instead of being summarized as an
    /// unknown callee, and `$stop` is the stop request a function body
    /// issues, which does not suspend.
    Entered {
        dispatch: &'a VirtualDispatch,
        slots: HashSet<usize>,
        functions: HashSet<usize>,
        /// Callees entered whose bodies are still to walk, and whether a walk
        /// is draining them.
        pending: Vec<usize>,
        draining: bool,
    },
}

/// State of one effect walk. Constructor recipes and native accesses are
/// expanded inline, each once: a later or nested use adds no effect.
struct CallVisits<'a> {
    allocations: HashSet<usize>,
    accesses: HashSet<usize>,
    callees: Callees<'a>,
    /// Statements whose effects are known, of those recorded since a mark
    /// ([`NestedEffects`]).
    nested: Option<(&'a effects::KnownStatements, usize)>,
    /// A call of a function that keeps no state between calls adds only the
    /// effects of its body ([`stateless_function`]); every other call stays
    /// a runtime service.
    stateless_calls: bool,
}

impl<'a> CallVisits<'a> {
    fn new(callees: Callees<'a>) -> Self {
        Self {
            allocations: HashSet::new(),
            accesses: HashSet::new(),
            callees,
            nested: None,
            stateless_calls: false,
        }
    }

    /// [`Self::summarized`] for a walk that asks whether evaluating the
    /// statements again, or in another order among the processes, could be
    /// told from their stores alone.
    fn summarized_stateless_calls(summaries: &'a EffectSummaries) -> Self {
        Self {
            stateless_calls: true,
            ..Self::summarized(summaries)
        }
    }

    fn summarized(summaries: &'a EffectSummaries) -> Self {
        Self::new(Callees::Summarized(summaries))
    }

    fn recording() -> Self {
        Self::new(Callees::Recorded {
            targets: BTreeSet::new(),
            callees: Vec::new(),
        })
    }

    /// The call targets in order and the called subprograms of a recording
    /// walk.
    fn into_recorded(self) -> (Box<[CallTarget]>, Vec<usize>) {
        match self.callees {
            Callees::Recorded { targets, callees } => (targets.into_iter().collect(), callees),
            Callees::Summarized(_) | Callees::Entered { .. } => (Box::default(), Vec::new()),
        }
    }

    /// Add the `Terminate` effect of an access whose rendered code leaves the
    /// frame on its own failure path (`Frame::exit_on_failed_access`): the
    /// callers of a subprogram must leave after the call, but the statement
    /// with the access needs no check after it.
    fn push_checked_exit(&self, effects: &mut EffectSet) {
        if self.nested.is_none() {
            effects.push(ExecutionEffect::Terminate);
        }
    }

    fn record(&mut self, target: CallTarget) {
        if let Callees::Recorded { targets, .. } = &mut self.callees {
            targets.insert(target);
        }
    }
}

/// Whether a call of `function` enters one known function that has a body and
/// keeps nothing between calls: an automatic function (fresh formals, locals
/// and result per call) reached without a receiver or dispatch (`dispatched`).
/// A task, a static function (its storage persists), an import and a method,
/// virtual or interface call are not.
fn stateless_function(ir: &IrModel, function: usize, dispatched: bool) -> bool {
    !dispatched
        && ir.funcs.get(function).is_some_and(|function| {
            function.automatic
                && !function.is_task
                && function.locals.is_empty()
                && function.dpi_import().is_none()
        })
}

/// Whether a statement may run a callback of a VPI application before its
/// process continues (`cbForce` and `cbRelease`, an error or assertion
/// callback, the thread callbacks of a fork, an event trigger, and the value
/// changes an output task delivers at its check, T1-D11). The callback may end the run with
/// `vpi_control(vpiFinish)`, and the process must not go on then (38.4,
/// S43-D8).
fn runs_application_callbacks(statement: &IrStmt) -> bool {
    matches!(
        statement,
        IrStmt::Force { .. }
            | IrStmt::Release { .. }
            | IrStmt::Severity { .. }
            | IrStmt::ImmediateAssertion { .. }
            | IrStmt::Fork { .. }
            | IrStmt::CapturedFork { .. }
            | IrStmt::DisableFork
            | IrStmt::EventTrigger { .. }
            | IrStmt::Display { .. }
            | IrStmt::DisplayTyped { .. }
            | IrStmt::MonitorSet { .. }
    )
}

/// The effect of a call that checks for changes (T1-D11): a value change
/// callback of a VPI application may end the run there.
fn push_check_effects(ir: &IrModel, effects: &mut EffectSet) {
    if ir.vpi_catalog {
        effects.push(ExecutionEffect::Terminate);
    }
}

fn collect_effects(
    ir: &IrModel,
    statements: &[IrStmt],
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    for statement in statements {
        if effects.found() {
            return;
        }
        crate::work::count(crate::work::Work::EffectStatements, 1);
        let statement = statement.unlocated();
        if let Some((known, mark)) = visited_calls.nested {
            match known.get(&std::ptr::from_ref(statement)) {
                Some((at, has)) if *at >= mark => {
                    if *has {
                        effects.push_sought();
                    }
                    continue;
                }
                _ => {}
            }
        }
        match statement {
            IrStmt::InertialAssign { .. } | IrStmt::InertialEnable(_) => {
                effects.push(ExecutionEffect::EnqueueUpdate(ScheduleRegion::Active))
            }
            // Advances the instance's model-owned state record in place.
            IrStmt::UdpStep { .. } => effects.push(ExecutionEffect::ImmediateStore),
            IrStmt::FixedValueAssign { nba: true, .. }
            | IrStmt::FixedArrayFill { nba: true, .. }
            | IrStmt::FixedArrayCopy { nba: true, .. }
            | IrStmt::StreamAssign { nba: true, .. }
            | IrStmt::Assign { nba: true, .. }
            | IrStmt::DelayedAssign { .. }
            | IrStmt::DelayedStringAssign { .. }
            | IrStmt::DelayedChandleAssign { .. } => effects.push(ExecutionEffect::EnqueueUpdate(
                ScheduleRegion::NonblockingAssign,
            )),
            IrStmt::Container(operation)
                if matches!(
                    **operation,
                    IrContainerStmt::Nonblocking { .. }
                        | IrContainerStmt::ContainerNonblocking { .. }
                        | IrContainerStmt::NbaHoldRelease { .. }
                ) =>
            {
                effects.push(ExecutionEffect::EnqueueUpdate(
                    ScheduleRegion::NonblockingAssign,
                ))
            }
            IrStmt::ClockingDrive { .. } => effects.push(ExecutionEffect::EnqueueUpdate(
                ScheduleRegion::ReNonblockingAssign,
            )),
            // A use of a view bound through a null handle ends the run.
            IrStmt::InterfaceBind(_) => effects.push(ExecutionEffect::Terminate),
            IrStmt::FixedValueAssign { nba: false, .. }
            | IrStmt::FixedArrayOrder(_)
            | IrStmt::RealArrayOrder(_)
            | IrStmt::FixedArrayDeclare(_)
            | IrStmt::FixedArraySharedDeclare(_)
            | IrStmt::FixedArrayFill { nba: false, .. }
            | IrStmt::FixedArrayCopy { nba: false, .. }
            | IrStmt::Assign { nba: false, .. }
            | IrStmt::EventAssign { .. }
            | IrStmt::EventCapture { .. }
            | IrStmt::EventDeclare { .. }
            | IrStmt::DeclLocal { .. }
            | IrStmt::SharedLocal { .. }
            | IrStmt::Force { .. }
            | IrStmt::Release { .. }
            | IrStmt::Container(_)
            | IrStmt::StreamAssign { nba: false, .. } => {
                effects.push(ExecutionEffect::ImmediateStore)
            }
            IrStmt::ClockingSample { .. } => {
                effects.push(ExecutionEffect::ImmediateStore);
                effects.push(ExecutionEffect::RuntimeService);
            }
            IrStmt::SampledClockTick { .. } => effects.push(ExecutionEffect::RuntimeService),
            IrStmt::AssertionClockPulse { .. } => {
                effects.push(ExecutionEffect::ImmediateStore);
                effects.push(ExecutionEffect::RuntimeService);
            }
            // Updates the runtime-owned source stamps of a module path set.
            IrStmt::ModulePathStamp { .. } => effects.push(ExecutionEffect::RuntimeService),
            // Changes a runtime-owned switch state and, at the end of the
            // drain, republishes the member nets of its network.
            IrStmt::SwitchControl { .. } => effects.push(ExecutionEffect::RuntimeService),
            // Runs the changed timing check sets: runtime-owned stamps and
            // reports, plus blocking writes of notifiers and delayed signals.
            IrStmt::TimingCheckStep => {
                effects.push(ExecutionEffect::ImmediateStore);
                effects.push(ExecutionEffect::RuntimeService);
            }
            IrStmt::PlusArg(_) | IrStmt::Stochastic(_) => {
                effects.push(ExecutionEffect::ImmediateStore);
                effects.push(ExecutionEffect::RuntimeService);
            }
            // Object statements can mutate storage, print, or evaluate a
            // string call. Keep the summary conservative across those forms.
            IrStmt::Object(statement) => {
                effects.push(ExecutionEffect::ImmediateStore);
                effects.push(ExecutionEffect::RuntimeService);
                if matches!(
                    &**statement,
                    IrObjectStmt::ProcessAwait(_)
                        | IrObjectStmt::SemaphoreGet(..)
                        | IrObjectStmt::ProcessControl {
                            op: crate::sim::ir::IrProcessControl::Suspend,
                            ..
                        }
                ) {
                    effects.push(ExecutionEffect::Suspend);
                }
            }
            IrStmt::Delay { .. }
            | IrStmt::ClockingCycleWait { .. }
            | IrStmt::WaitEvents { .. }
            | IrStmt::WaitAny { .. }
            | IrStmt::WaitCond { .. }
            | IrStmt::WaitFork => effects.push(ExecutionEffect::Suspend),
            IrStmt::Expect { .. } => {
                effects.push(ExecutionEffect::RuntimeService);
                effects.push(ExecutionEffect::Suspend);
            }
            IrStmt::WaitEventTriggered { body, .. } => {
                effects.push(ExecutionEffect::Suspend);
                collect_effects(ir, body, effects, visited_calls);
            }
            IrStmt::WaitOrder {
                success, failure, ..
            } => {
                effects.push(ExecutionEffect::Suspend);
                collect_effects(ir, success, effects, visited_calls);
                collect_effects(ir, failure, effects, visited_calls);
            }
            IrStmt::EventTrigger { .. }
            | IrStmt::ClockingEventTrigger { .. }
            | IrStmt::NonblockingEventTrigger { .. } => effects.push(ExecutionEffect::Trigger),
            IrStmt::NonblockingEventTriggerWhen { specs, .. }
            | IrStmt::NonblockingEventAssignWhen { specs, .. } => {
                effects.push(ExecutionEffect::Trigger);
                // Waiting on a null event ends the simulation (S14-D8).
                if specs.iter().any(|(source, _)| {
                    matches!(
                        source,
                        IrWaitSrc::Event(_) | IrWaitSrc::FilteredEvent { .. }
                    )
                }) {
                    effects.push(ExecutionEffect::Terminate);
                }
            }
            IrStmt::Fork {
                join_kind,
                branches,
                ..
            } => {
                effects.push(ExecutionEffect::Spawn);
                if !branches.is_empty() && join_kind.suspends() {
                    effects.push(ExecutionEffect::Suspend);
                }
            }
            IrStmt::CapturedFork {
                join_kind,
                branches,
                ..
            } => {
                effects.push(ExecutionEffect::Spawn);
                if !branches.is_empty() && join_kind.suspends() {
                    effects.push(ExecutionEffect::Suspend);
                }
            }
            IrStmt::DisableFork
            | IrStmt::DisableTarget { .. }
            | IrStmt::DeferredAssertionDisable { .. }
            | IrStmt::QueueProceduralAssertion { .. }
            | IrStmt::ActivationScope { .. } => {
                effects.push(ExecutionEffect::RuntimeService);
                if matches!(statement, IrStmt::DisableTarget { .. }) {
                    effects.push(ExecutionEffect::Terminate);
                    effects.push(ExecutionEffect::Disable);
                }
            }
            IrStmt::System(_) => effects.push(ExecutionEffect::RuntimeService),
            IrStmt::VpiCall { .. } => {
                effects.push(ExecutionEffect::RuntimeService);
                effects.push(ExecutionEffect::Terminate);
            }
            IrStmt::AssertionControl { kind, .. } => {
                effects.push(ExecutionEffect::RuntimeService);
                if matches!(
                    kind,
                    crate::sim::ir::IrAssertionControlKind::Kill
                        | crate::sim::ir::IrAssertionControlKind::Control
                ) {
                    effects.push(ExecutionEffect::Terminate);
                }
            }
            IrStmt::MemoryAccess(task) => {
                effects.push(ExecutionEffect::RuntimeService);
                // A load into an image target stores the root back.
                if task.image_target().is_some() {
                    effects.push(ExecutionEffect::ImmediateStore);
                }
            }
            IrStmt::Memory { .. } | IrStmt::RandomSeed { .. } | IrStmt::RandomStateSet { .. } => {
                effects.push(ExecutionEffect::RuntimeService)
            }
            IrStmt::Randomize(_) => effects.push(ExecutionEffect::RuntimeService),
            // A statement coverage hit only counts in model storage.
            IrStmt::Coverage(operation)
                if matches!(
                    operation.as_ref(),
                    crate::sim::ir::IrCoverageStmt::StatementHit { .. }
                ) => {}
            IrStmt::Coverage(operation) => {
                effects.push(ExecutionEffect::RuntimeService);
                if operation.written_access().is_some() {
                    effects.push(ExecutionEffect::ImmediateStore);
                }
                // A bins array size that is not positive (at construction),
                // an illegal bin hit (when sampling) and an option value out
                // of range end the run (S45-D3, S45-D5).
                if matches!(
                    operation.as_ref(),
                    crate::sim::ir::IrCoverageStmt::Ready { .. }
                        | crate::sim::ir::IrCoverageStmt::SampleInstance { .. }
                        | crate::sim::ir::IrCoverageStmt::SampleRegistered { .. }
                ) || matches!(
                    operation.as_ref(),
                    crate::sim::ir::IrCoverageStmt::Option { option, .. } if option.is_bounded()
                ) || matches!(
                    operation.as_ref(),
                    crate::sim::ir::IrCoverageStmt::TypeOption { option, .. } if option.is_bounded()
                ) {
                    effects.push(ExecutionEffect::Terminate);
                }
                if let Some(function) = operation.called_function() {
                    visited_calls.record(CallTarget::of_call(function, false, None));
                    collect_callee_effects(ir, function, false, effects, visited_calls);
                }
            }
            IrStmt::Display { .. }
            | IrStmt::DisplayTyped { .. }
            | IrStmt::ImmediateAssertion { .. }
            | IrStmt::DeferredImmediateAssertion { .. }
            | IrStmt::MonitorSet { .. }
            | IrStmt::FileControl { .. }
            | IrStmt::MonitorEnable(_)
            | IrStmt::WaveFile(_)
            | IrStmt::WaveDumpVars(_)
            | IrStmt::WaveOn
            | IrStmt::WaveOff
            | IrStmt::WaveDumpAll
            | IrStmt::WaveFlush
            | IrStmt::WaveIgnored { .. }
            | IrStmt::WaveLimit(_)
            | IrStmt::PrintTimescale { .. }
            | IrStmt::SdfAnnotate { .. }
            | IrStmt::TimeFormat { .. } => effects.push(ExecutionEffect::RuntimeService),
            IrStmt::Severity { level, .. } => {
                effects.push(ExecutionEffect::RuntimeService);
                if level.is_fatal() {
                    effects.push(ExecutionEffect::Terminate);
                }
            }
            IrStmt::Finish | IrStmt::FinishControl { .. } | IrStmt::ProgramExit => {
                effects.push(ExecutionEffect::RuntimeService);
                effects.push(ExecutionEffect::Terminate);
            }
            IrStmt::StopControl { .. } => {
                effects.push(ExecutionEffect::RuntimeService);
                if !matches!(visited_calls.callees, Callees::Entered { .. }) {
                    effects.push(ExecutionEffect::Suspend);
                }
            }
            IrStmt::Call(call) => {
                // Imported DPI calls are deliberately classified as runtime
                // services too.  Even a declaration marked `pure` is a
                // foreign boundary whose optimizer-safe input-only contract
                // was checked during lowering; retaining the effect keeps an
                // observable native implementation from being removed or
                // reordered by a later pass.
                let dispatched =
                    call.virtual_dispatch || call.virtual_call.is_some() || call.receiver.is_some();
                if !(visited_calls.stateless_calls
                    && stateless_function(ir, call.function_index(), dispatched))
                {
                    effects.push(ExecutionEffect::RuntimeService);
                }
                if call
                    .args()
                    .iter()
                    .any(|arg| !matches!(arg, IrCallArg::Val(_)))
                    || !call.copyouts().is_empty()
                {
                    effects.push(ExecutionEffect::ImmediateStore);
                }
                if let Some(receiver) = &call.receiver {
                    collect_chandle_effects(ir, receiver, effects, visited_calls);
                }
                if let Some(virtual_call) = &call.virtual_call {
                    // A null receiver is a fatal run-time error.
                    effects.push(ExecutionEffect::Terminate);
                    collect_chandle_effects(ir, &virtual_call.receiver, effects, visited_calls);
                }
                visited_calls.record(CallTarget::of_call(
                    call.function_index(),
                    call.virtual_dispatch,
                    call.virtual_call.as_ref(),
                ));
                collect_callee_effects(
                    ir,
                    call.function_index(),
                    call.virtual_dispatch || call.virtual_call.is_some(),
                    effects,
                    visited_calls,
                );
            }
            IrStmt::While { .. }
            | IrStmt::Repeat { .. }
            | IrStmt::For { .. }
            | IrStmt::Forever { .. } => effects.push(ExecutionEffect::Terminate),
            _ => {}
        }
        if ir.vpi_catalog && runs_application_callbacks(statement) {
            effects.push(ExecutionEffect::Terminate);
        }
        collect_statement_expression_effects(ir, statement, effects, visited_calls);
        match statement {
            IrStmt::Block(body)
            | IrStmt::While { body, .. }
            | IrStmt::Repeat { body, .. }
            | IrStmt::Forever { body }
            | IrStmt::WaitCond { body, .. }
            | IrStmt::ActivationScope { body, .. } => {
                collect_effects(ir, body, effects, visited_calls)
            }
            IrStmt::If { then_, els, .. } => {
                collect_effects(ir, then_, effects, visited_calls);
                if let Some(els) = els {
                    collect_effects(ir, els, effects, visited_calls);
                }
            }
            IrStmt::ImmediateAssertion {
                if_true, if_false, ..
            } => {
                if let Some(if_true) = if_true {
                    collect_effects(ir, if_true, effects, visited_calls);
                }
                if let Some(if_false) = if_false {
                    collect_effects(ir, if_false, effects, visited_calls);
                }
            }
            IrStmt::DeferredImmediateAssertion { .. } => {}
            IrStmt::For {
                init, incr, body, ..
            } => {
                collect_effects(ir, init, effects, visited_calls);
                collect_effects(ir, incr, effects, visited_calls);
                collect_effects(ir, body, effects, visited_calls);
            }
            IrStmt::Case { items, .. } => {
                for item in items {
                    collect_effects(ir, item.body(), effects, visited_calls);
                }
            }
            _ => {}
        }
    }
}

/// In a walk that enters callees, collect the effects of every implementation
/// of the slot `function` dispatches through. False when the walk summarizes
/// virtual calls, or the slot has an inline-expanded implementation, whose
/// specializations dispatch through other slots.
fn collect_virtual_effects(
    ir: &IrModel,
    function: usize,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) -> bool {
    let Callees::Entered {
        dispatch, slots, ..
    } = &mut visited_calls.callees
    else {
        return false;
    };
    let Some(slot) = ir
        .funcs
        .get(function)
        .and_then(|callee| callee.virtual_slot)
    else {
        return false;
    };
    let implementations = dispatch.functions(slot);
    if implementations
        .iter()
        .any(|index| ir.funcs[*index].inline_expanded)
    {
        return false;
    }
    if !slots.insert(slot) {
        return true;
    }
    for &index in implementations {
        collect_callee_effects(ir, index, false, effects, visited_calls);
    }
    true
}

fn collect_callee_effects(
    ir: &IrModel,
    function: usize,
    conservative: bool,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    if conservative && !collect_virtual_effects(ir, function, effects, visited_calls) {
        push_unknown_callee_effects(effects);
    }
    if effects.found() {
        return;
    }
    if ir.funcs.get(function).is_none() {
        push_unknown_callee_effects(effects);
        return;
    }
    match &mut visited_calls.callees {
        Callees::Summarized(summaries) => match summaries.of_call(function) {
            Some(summary) => effects.extend(summary),
            None => push_unknown_callee_effects(effects),
        },
        Callees::Recorded { callees, .. } => callees.push(function),
        Callees::Entered {
            functions,
            pending,
            draining,
            ..
        } => {
            if functions.insert(function) {
                // A callee met while another body is walked waits for the
                // outermost call, so the stack holds one body however long a
                // chain of calls is.
                pending.push(function);
                if !std::mem::replace(draining, true) {
                    collect_entered_effects(ir, effects, visited_calls);
                }
            }
        }
    }
}

/// The effects of the bodies still to walk and of those they enter.
fn collect_entered_effects(ir: &IrModel, effects: &mut EffectSet, visited_calls: &mut CallVisits) {
    while let Callees::Entered {
        pending, draining, ..
    } = &mut visited_calls.callees
    {
        let Some(function) = pending.pop() else {
            *draining = false;
            return;
        };
        let Some(callee) = ir.funcs.get(function) else {
            continue;
        };
        // Imported native code cannot suspend beneath its foreign frame, but
        // it can synchronously request finish or kill through the runtime.
        if callee.dpi_import().is_some() {
            effects.push(ExecutionEffect::Terminate);
        }
        collect_effects(ir, &callee.body, effects, visited_calls);
        collect_export_effects(ir, function, effects, visited_calls);
    }
}

fn push_unknown_callee_effects(effects: &mut EffectSet) {
    effects.push(ExecutionEffect::Suspend);
    effects.push(ExecutionEffect::Terminate);
    effects.push(ExecutionEffect::Disable);
}

fn collect_statement_expression_effects(
    ir: &IrModel,
    statement: &IrStmt,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    let statement = statement.unlocated();
    for value in statement.delay_expressions() {
        collect_expression_effects(ir, value, effects, visited_calls);
    }
    match statement {
        IrStmt::FixedValueAssign { dst, src, .. } => {
            collect_fixed_value_effects(ir, src, effects, visited_calls);
            for selector in &dst.selectors {
                collect_expression_effects(ir, &selector.value, effects, visited_calls);
            }
        }
        IrStmt::System(Some(command)) => {
            collect_string_effects(ir, command, effects, visited_calls);
        }
        IrStmt::VpiCall { args, .. } | IrStmt::UdpStep { inputs: args, .. } => {
            for arg in args {
                collect_expression_effects(ir, arg, effects, visited_calls);
            }
        }
        IrStmt::SwitchControl { state, .. } => {
            collect_expression_effects(ir, state, effects, visited_calls);
        }
        IrStmt::RandomSeed { seed } => {
            collect_expression_effects(ir, seed, effects, visited_calls);
        }
        IrStmt::QueueProceduralAssertion { captures, .. } | IrStmt::Expect { captures, .. } => {
            for capture in captures {
                collect_expression_effects(ir, capture, effects, visited_calls);
            }
        }
        IrStmt::Randomize(operation) => {
            for expression in operation.expressions() {
                collect_expression_effects(ir, expression, effects, visited_calls);
            }
            for handle in operation.chandles() {
                collect_chandle_effects(ir, handle, effects, visited_calls);
            }
        }
        IrStmt::Coverage(operation) => {
            for expression in operation.expressions() {
                collect_expression_effects(ir, expression, effects, visited_calls);
            }
            for value in operation.strings() {
                collect_string_effects(ir, value, effects, visited_calls);
            }
            for handle in operation.chandles() {
                collect_chandle_effects(ir, handle, effects, visited_calls);
            }
        }
        IrStmt::RandomStateSet { state } => {
            collect_string_effects(ir, state, effects, visited_calls);
        }
        IrStmt::MemoryAccess(task) => {
            match &task.storage {
                IrMemoryStorage::Image(IrMemoryImage::Target(lhs)) => {
                    collect_lhs_expression_effects(ir, lhs, effects, visited_calls)
                }
                IrMemoryStorage::Image(IrMemoryImage::Value(value)) => {
                    collect_expression_effects(ir, value, effects, visited_calls)
                }
                IrMemoryStorage::Container(_) => {}
            }
            collect_string_effects(ir, &task.path, effects, visited_calls);
            for selector in &task.selectors {
                collect_expression_effects(ir, &selector.value, effects, visited_calls);
            }
            for bound in [&task.start, &task.finish].into_iter().flatten() {
                collect_expression_effects(ir, bound, effects, visited_calls);
            }
            if let Some(text) = &task.text {
                collect_string_effects(ir, text, effects, visited_calls);
            }
        }
        IrStmt::Memory {
            path,
            text,
            view,
            start,
            finish,
            ..
        } => {
            collect_string_effects(ir, path, effects, visited_calls);
            for selector in &view.selectors {
                collect_expression_effects(ir, &selector.value, effects, visited_calls);
            }
            if let Some(start) = start {
                collect_expression_effects(ir, start, effects, visited_calls);
            }
            if let Some(finish) = finish {
                collect_expression_effects(ir, finish, effects, visited_calls);
            }
            if let Some(text) = text {
                collect_string_effects(ir, text, effects, visited_calls);
            }
        }
        IrStmt::Container(operation) => match operation.as_ref() {
            IrContainerStmt::BitStreamAssign { stream, .. } => {
                collect_bit_stream_effects(ir, stream, effects, visited_calls)
            }
            operation => operation.expressions(&mut |expression| {
                collect_expression_effects(ir, expression, effects, visited_calls)
            }),
        },
        IrStmt::PlusArg(expression) => {
            collect_expression_effects(ir, expression, effects, visited_calls)
        }
        IrStmt::StreamAssign {
            source, targets, ..
        } => {
            collect_expression_effects(ir, source, effects, visited_calls);
            for target in targets {
                match target {
                    IrStreamTarget::Packed { lhs, .. } => {
                        collect_lhs_expression_effects(ir, lhs, effects, visited_calls)
                    }
                    IrStreamTarget::Container { selector, .. } => {
                        if let Some(selector) = selector {
                            collect_stream_selector_effects(ir, selector, effects, visited_calls);
                        }
                    }
                    IrStreamTarget::FixedSelector { selector, .. } => {
                        collect_stream_selector_effects(ir, selector, effects, visited_calls);
                    }
                    IrStreamTarget::FixedImageSelector {
                        target, selector, ..
                    } => {
                        collect_lhs_expression_effects(ir, target, effects, visited_calls);
                        collect_stream_selector_effects(ir, selector, effects, visited_calls);
                    }
                }
            }
        }
        IrStmt::Object(operation) => {
            operation.expressions(&mut |expression| {
                collect_expression_effects(ir, expression, effects, visited_calls)
            });
            collect_object_statement_effects(ir, operation, effects, visited_calls);
        }
        IrStmt::InterfaceBind(binding) => {
            collect_chandle_effects(ir, &binding.handle, effects, visited_calls)
        }
        IrStmt::DeclLocal {
            init: Some(init), ..
        }
        | IrStmt::SharedLocal {
            init: Some(init), ..
        } => collect_expression_effects(ir, init, effects, visited_calls),
        IrStmt::ClockingCycleWait { count, .. } => {
            collect_expression_effects(ir, count, effects, visited_calls)
        }
        IrStmt::FixedArrayFill { value, .. } => {
            collect_expression_effects(ir, value, effects, visited_calls)
        }
        IrStmt::FixedArrayOrder(order) => order.expressions(&mut |child| {
            collect_expression_effects(ir, child, effects, visited_calls)
        }),
        IrStmt::RealArrayOrder(order) => order.expressions(&mut |child| {
            collect_expression_effects(ir, child, effects, visited_calls)
        }),
        IrStmt::ClockingDrive {
            lhs, rhs, cycles, ..
        } => {
            collect_expression_effects(ir, rhs, effects, visited_calls);
            if let Some(cycles) = cycles {
                collect_expression_effects(ir, cycles, effects, visited_calls);
            }
            collect_lhs_expression_effects(ir, lhs, effects, visited_calls);
        }
        IrStmt::Assign { lhs, rhs, .. }
        | IrStmt::DelayedAssign { lhs, rhs, .. }
        | IrStmt::InertialAssign { lhs, rhs, .. } => {
            collect_expression_effects(ir, rhs, effects, visited_calls);
            collect_lhs_expression_effects(ir, lhs, effects, visited_calls);
        }
        IrStmt::InertialEnable(enable) => {
            collect_expression_effects(ir, &enable.zero_rhs, effects, visited_calls);
            collect_expression_effects(ir, &enable.one_rhs, effects, visited_calls);
            collect_lhs_expression_effects(ir, &enable.zero_lhs, effects, visited_calls);
            collect_lhs_expression_effects(ir, &enable.one_lhs, effects, visited_calls);
        }
        IrStmt::Stochastic(operation) => match operation.as_ref() {
            IrStochasticStmt::Initialize {
                q_id,
                q_type,
                max_length,
                status,
            } => {
                collect_expression_effects(ir, q_id, effects, visited_calls);
                collect_expression_effects(ir, q_type, effects, visited_calls);
                collect_expression_effects(ir, max_length, effects, visited_calls);
                collect_lhs_expression_effects(ir, status, effects, visited_calls);
            }
            IrStochasticStmt::Add {
                q_id,
                job_id,
                inform_id,
                status,
            } => {
                collect_expression_effects(ir, q_id, effects, visited_calls);
                collect_expression_effects(ir, job_id, effects, visited_calls);
                collect_expression_effects(ir, inform_id, effects, visited_calls);
                collect_lhs_expression_effects(ir, status, effects, visited_calls);
            }
            IrStochasticStmt::Remove {
                q_id,
                job_id,
                inform_id,
                status,
            } => {
                collect_expression_effects(ir, q_id, effects, visited_calls);
                collect_lhs_expression_effects(ir, job_id, effects, visited_calls);
                collect_lhs_expression_effects(ir, inform_id, effects, visited_calls);
                collect_lhs_expression_effects(ir, status, effects, visited_calls);
            }
            IrStochasticStmt::Exam {
                q_id,
                stat_code,
                stat_value,
                status,
            } => {
                collect_expression_effects(ir, q_id, effects, visited_calls);
                collect_expression_effects(ir, stat_code, effects, visited_calls);
                collect_lhs_expression_effects(ir, stat_value, effects, visited_calls);
                collect_lhs_expression_effects(ir, status, effects, visited_calls);
            }
        },
        IrStmt::NonblockingEventAssignWhen {
            lhs,
            rhs,
            repeat,
            captures,
            ..
        } => {
            collect_expression_effects(ir, rhs, effects, visited_calls);
            collect_lhs_expression_effects(ir, lhs, effects, visited_calls);
            if let Some(repeat) = repeat {
                collect_expression_effects(ir, repeat, effects, visited_calls);
            }
            for capture in captures {
                collect_expression_effects(ir, capture.initial(), effects, visited_calls);
            }
        }
        IrStmt::DelayedStringAssign { rhs, .. } => {
            rhs.expressions(&mut |expression| {
                collect_expression_effects(ir, expression, effects, visited_calls)
            });
        }
        IrStmt::DelayedChandleAssign { rhs, .. } => {
            collect_chandle_effects(ir, rhs, effects, visited_calls)
        }
        IrStmt::EventTrigger { ev }
        | IrStmt::NonblockingEventTrigger { ev, .. }
        | IrStmt::NonblockingEventTriggerWhen { ev, .. } => {
            collect_event_effects(ir, ev, effects, visited_calls)
        }
        IrStmt::EventAssign { .. }
        | IrStmt::EventCapture { .. }
        | IrStmt::EventDeclare { .. }
        | IrStmt::ClockingSample { .. }
        | IrStmt::SampledClockTick { .. }
        | IrStmt::AssertionClockPulse { .. } => {}
        IrStmt::If { cond: rhs, .. }
        | IrStmt::While { cond: rhs, .. }
        | IrStmt::Repeat { count: rhs, .. }
        | IrStmt::WaitCond { cond: rhs, .. }
        | IrStmt::WaveLimit(rhs) => collect_expression_effects(ir, rhs, effects, visited_calls),
        IrStmt::WaveFileValue(path) => {
            effects.push(ExecutionEffect::RuntimeService);
            collect_string_effects(ir, path, effects, visited_calls);
        }
        IrStmt::ImmediateAssertion { condition, .. } => {
            collect_expression_effects(ir, condition, effects, visited_calls)
        }
        IrStmt::AssertionControl { args, .. } => {
            for argument in args {
                collect_expression_effects(ir, argument, effects, visited_calls);
            }
        }
        IrStmt::DeferredImmediateAssertion {
            condition,
            if_true,
            if_false,
            ..
        } => {
            collect_expression_effects(ir, condition, effects, visited_calls);
            for action in if_true.iter().chain(if_false.iter()) {
                for capture in action.captures() {
                    collect_expression_effects(ir, capture.initial(), effects, visited_calls);
                }
            }
        }
        IrStmt::WaitEventTriggered { body, .. } => {
            collect_effects(ir, body, effects, visited_calls)
        }
        IrStmt::WaitOrder {
            success, failure, ..
        } => {
            collect_effects(ir, success, effects, visited_calls);
            collect_effects(ir, failure, effects, visited_calls);
        }
        IrStmt::Force { lhs, value, .. } => {
            collect_expression_effects(ir, value, effects, visited_calls);
            collect_lhs_expression_effects(ir, lhs, effects, visited_calls);
        }
        IrStmt::Release { lhs } => collect_lhs_expression_effects(ir, lhs, effects, visited_calls),
        IrStmt::For { cond, .. } => collect_expression_effects(ir, cond, effects, visited_calls),
        IrStmt::Case { sel, items, .. } => {
            collect_expression_effects(ir, sel, effects, visited_calls);
            for item in items {
                for expression in item.expressions() {
                    collect_expression_effects(ir, expression, effects, visited_calls);
                }
            }
        }
        IrStmt::CapturedFork { branches, .. } => {
            for branch in branches {
                for capture in branch.captures() {
                    collect_expression_effects(ir, capture.initial(), effects, visited_calls);
                }
            }
        }
        IrStmt::Display { args, .. } => {
            for (expression, _) in args {
                collect_expression_effects(ir, expression, effects, visited_calls);
            }
        }
        IrStmt::DisplayTyped {
            args, descriptor, ..
        } => {
            if let Some(descriptor) = descriptor {
                collect_expression_effects(ir, descriptor, effects, visited_calls);
            }
            for argument in args {
                match argument {
                    IrDisplayArg::Packed(expression)
                    | IrDisplayArg::Real(expression)
                    | IrDisplayArg::Strength(expression) => {
                        collect_expression_effects(ir, expression, effects, visited_calls)
                    }
                    IrDisplayArg::String(value) | IrDisplayArg::Text(value) => {
                        collect_string_effects(ir, value, effects, visited_calls)
                    }
                }
            }
        }
        IrStmt::Severity { args, .. } => {
            for argument in args {
                match argument {
                    IrDisplayArg::Packed(expression)
                    | IrDisplayArg::Real(expression)
                    | IrDisplayArg::Strength(expression) => {
                        collect_expression_effects(ir, expression, effects, visited_calls)
                    }
                    IrDisplayArg::String(value) | IrDisplayArg::Text(value) => {
                        collect_string_effects(ir, value, effects, visited_calls)
                    }
                }
            }
        }
        IrStmt::MonitorSet {
            descriptor: Some(descriptor),
            ..
        }
        | IrStmt::FileControl {
            descriptor: Some(descriptor),
            ..
        } => collect_expression_effects(ir, descriptor, effects, visited_calls),
        IrStmt::TimeFormat {
            units,
            precision,
            suffix,
            minimum_field_width,
        } => {
            for expression in [units, precision, minimum_field_width] {
                collect_expression_effects(ir, expression, effects, visited_calls);
            }
            collect_string_effects(ir, suffix, effects, visited_calls);
        }
        IrStmt::Call(call) => {
            for argument in call.args() {
                collect_argument_effects(ir, argument, effects, visited_calls);
            }
            for (_, _, init) in call.temps() {
                if let Some(init) = init {
                    collect_expression_effects(ir, init, effects, visited_calls);
                }
            }
            for (lhs, ..) in call.copyouts() {
                collect_lhs_expression_effects(ir, lhs, effects, visited_calls);
            }
        }
        IrStmt::Return { value: Some(value) } => {
            collect_expression_effects(ir, value, effects, visited_calls)
        }
        _ => {}
    }
}

fn collect_stream_selector_effects(
    ir: &IrModel,
    selector: &IrStreamSelector,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    match selector {
        IrStreamSelector::Index(index) => {
            collect_expression_effects(ir, index, effects, visited_calls)
        }
        IrStreamSelector::Range { left, right } => {
            collect_expression_effects(ir, left, effects, visited_calls);
            collect_expression_effects(ir, right, effects, visited_calls);
        }
        IrStreamSelector::Indexed { base, width, .. } => {
            collect_expression_effects(ir, base, effects, visited_calls);
            collect_expression_effects(ir, width, effects, visited_calls);
        }
    }
}

fn collect_native_access_effects(
    ir: &IrModel,
    name: &str,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    let name = name.strip_prefix('&').unwrap_or(name);
    let Some((index, access)) = ir.native_access(name) else {
        return;
    };
    // A null virtual-interface receiver is a fatal run-time error.
    if matches!(
        access.kind,
        crate::sim::ir::IrNativeAccessKind::InterfaceMember { .. }
            | crate::sim::ir::IrNativeAccessKind::InterfaceEvent { .. }
    ) {
        effects.push(ExecutionEffect::Terminate);
    }
    // Malformed cycles cannot recurse indefinitely.
    if visited_calls.accesses.insert(index) {
        collect_chandle_effects(ir, &access.receiver, effects, visited_calls);
    }
}

fn collect_argument_effects(
    ir: &IrModel,
    argument: &IrCallArg,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    match argument {
        IrCallArg::Val(value) => collect_expression_effects(ir, value, effects, visited_calls),
        IrCallArg::StringVal(value) => collect_string_effects(ir, value, effects, visited_calls),
        IrCallArg::ChandleVal(value) => collect_chandle_effects(ir, value, effects, visited_calls),
        IrCallArg::FixedValue(value) => {
            collect_fixed_value_effects(ir, value, effects, visited_calls)
        }
        IrCallArg::FixedArray(_)
        | IrCallArg::RealArray(_)
        | IrCallArg::NativeValue(_)
        | IrCallArg::NativeRefBound
        | IrCallArg::EventVal(_)
        | IrCallArg::EventAddr(_) => {}
        // Container outputs are copied back into caller storage after the
        // callee returns, independent of the callee's own statements.
        IrCallArg::Container(_) => effects.push(ExecutionEffect::ImmediateStore),
        IrCallArg::RealArrayValues(values) | IrCallArg::ContainerValues { values, .. } => {
            for value in values {
                collect_expression_effects(ir, value, effects, visited_calls);
            }
        }
        IrCallArg::NativeCall { call, .. } | IrCallArg::RealArrayCall { call, .. } => {
            for argument in &call.args {
                collect_argument_effects(ir, argument, effects, visited_calls);
            }
            visited_calls.record(CallTarget::of_call(call.function_index(), false, None));
            collect_callee_effects(ir, call.function_index(), false, effects, visited_calls)
        }
        IrCallArg::NativeLeaves { leaves, .. } => {
            for leaf in leaves {
                match &leaf.value {
                    crate::sim::ir::IrNativeLeafExpr::Packed(value)
                    | crate::sim::ir::IrNativeLeafExpr::Real(value) => {
                        collect_expression_effects(ir, value, effects, visited_calls)
                    }
                    crate::sim::ir::IrNativeLeafExpr::String(value) => {
                        collect_string_effects(ir, value, effects, visited_calls)
                    }
                    crate::sim::ir::IrNativeLeafExpr::Chandle(value) => {
                        collect_chandle_effects(ir, value, effects, visited_calls)
                    }
                }
            }
        }
        IrCallArg::OutAddr(address)
        | IrCallArg::StringOutAddr(address)
        | IrCallArg::ChandleAddr(address)
        | IrCallArg::ChandleRefAddr(address)
        | IrCallArg::EventSlot(address)
        | IrCallArg::StringRefAddr { addr: address, .. } => {
            collect_native_access_effects(ir, address, effects, visited_calls)
        }
        IrCallArg::ElementRef(reference) => {
            // An actual no index selects stops the run at the call, so the
            // callers of the calling subroutine must leave after it too.
            if reference.stop_unselected.is_some() {
                effects.push(ExecutionEffect::Terminate);
            }
            reference.expressions(&mut |child| {
                collect_expression_effects(ir, child, effects, visited_calls)
            });
            if let crate::sim::ir::IrElementRoot::Leaves { leaves, .. } = &reference.root {
                for (_, leaf) in leaves {
                    match leaf {
                        crate::sim::ir::IrLeafTarget::Address(address) => {
                            collect_native_access_effects(ir, address, effects, visited_calls)
                        }
                        crate::sim::ir::IrLeafTarget::Packed { lhs, .. } => {
                            collect_lhs_expression_effects(ir, lhs, effects, visited_calls)
                        }
                    }
                }
            }
        }
        IrCallArg::RefAddr {
            lhs,
            read,
            stop_unselected,
            ..
        } => {
            // A forwarded whole `ref` formal names what its own actual
            // selected: an unselected index already stopped there, or binds
            // the default with index checks off, so its stop never fires.
            if stop_unselected.is_some() && !matches!(lhs.as_ref(), IrLhs::Ref { bit: None, .. }) {
                effects.push(ExecutionEffect::Terminate);
            }
            collect_lhs_expression_effects(ir, lhs, effects, visited_calls);
            collect_expression_effects(ir, read, effects, visited_calls);
        }
        IrCallArg::OutTemp {
            init,
            writeback,
            storage_lhs,
            storage_read,
            selector_inits,
            ..
        } => {
            if let Some(value) = init {
                collect_expression_effects(ir, value, effects, visited_calls);
            }
            collect_lhs_expression_effects(ir, writeback, effects, visited_calls);
            if let Some(lhs) = storage_lhs {
                collect_lhs_expression_effects(ir, lhs, effects, visited_calls);
            }
            if let Some(value) = storage_read {
                collect_expression_effects(ir, value, effects, visited_calls);
            }
            for (_, _, _, _, value) in selector_inits {
                collect_expression_effects(ir, value, effects, visited_calls);
            }
        }
        IrCallArg::StringOutTemp {
            init,
            storage_read,
            writeback,
            storage_addr,
            ..
        } => {
            if let Some(value) = init {
                collect_string_effects(ir, value, effects, visited_calls);
            }
            if let Some(value) = storage_read {
                collect_string_effects(ir, value, effects, visited_calls);
            }
            collect_native_access_effects(ir, writeback, effects, visited_calls);
            if let Some(address) = storage_addr {
                collect_native_access_effects(ir, address, effects, visited_calls);
            }
        }
    }
}

fn collect_expression_effects(
    ir: &IrModel,
    expression: &IrExpr,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    match expression.kind() {
        IrExprKind::Mutation(mutation) => {
            effects.push(ExecutionEffect::ImmediateStore);
            collect_lhs_expression_effects(ir, &mutation.lhs, effects, visited_calls);
            collect_expression_effects(ir, &mutation.value, effects, visited_calls);
        }
        IrExprKind::DynamicCast(cast) => {
            effects.push(ExecutionEffect::ImmediateStore);
            // A failed task-form cast ends the run (decision S11-D1).
            if cast.failure_location.is_some() {
                effects.push(ExecutionEffect::Terminate);
            }
            collect_lhs_expression_effects(ir, &cast.lhs, effects, visited_calls);
            collect_expression_effects(ir, &cast.rhs, effects, visited_calls);
            if let Some(source) = &cast.class_source {
                collect_chandle_effects(ir, source, effects, visited_calls);
            }
            for value in &cast.valid_values {
                collect_expression_effects(ir, value, effects, visited_calls);
            }
        }
        IrExprKind::MatchCall(action) => {
            effects.push(ExecutionEffect::RuntimeService);
            for capture in action.captures() {
                collect_expression_effects(ir, capture.initial(), effects, visited_calls);
            }
        }
        IrExprKind::Sequence(sequence) => {
            collect_effects(ir, &sequence.statements, effects, visited_calls);
            collect_expression_effects(ir, &sequence.value, effects, visited_calls);
        }
        IrExprKind::TaggedSelect { base, steps, .. } => {
            effects.push(ExecutionEffect::RuntimeService);
            collect_expression_effects(ir, base, effects, visited_calls);
            for step in steps {
                collect_expression_effects(ir, &step.selection.base, effects, visited_calls);
            }
        }
        IrExprKind::Pattern(pattern) => {
            if let Some(binding) = &pattern.binding {
                effects.push(ExecutionEffect::ImmediateStore);
                collect_lhs_expression_effects(ir, binding, effects, visited_calls);
            }
            for check in &pattern.checks {
                if let Some(binding) = &check.binding {
                    effects.push(ExecutionEffect::ImmediateStore);
                    collect_lhs_expression_effects(ir, binding, effects, visited_calls);
                }
            }
            for binding in &pattern.native_bindings {
                effects.push(ExecutionEffect::ImmediateStore);
                if let crate::sim::ir::IrNativeBinding::Value { lhs, .. } = binding {
                    collect_lhs_expression_effects(ir, lhs, effects, visited_calls);
                }
                binding.expressions(&mut |child| {
                    collect_expression_effects(ir, child, effects, visited_calls)
                });
            }
            collect_expression_effects(ir, &pattern.value, effects, visited_calls);
            if let Some(constant) = &pattern.constant {
                collect_expression_effects(ir, constant, effects, visited_calls);
            }
            for check in &pattern.checks {
                if let Some(constant) = &check.constant {
                    collect_expression_effects(ir, constant, effects, visited_calls);
                }
            }
        }
        IrExprKind::CallFn(call) => {
            // Keep DPI imports on the conservative foreign-call effect path;
            // `pure` is metadata for validation and diagnostics, not a license
            // to speculate across an opaque native implementation.
            let dispatched =
                call.virtual_dispatch || call.virtual_call.is_some() || call.receiver.is_some();
            if !(visited_calls.stateless_calls
                && stateless_function(ir, call.function_index(), dispatched))
            {
                effects.push(ExecutionEffect::RuntimeService);
            }
            if call.args().iter().any(|arg| {
                matches!(
                    arg,
                    IrCallArg::OutTemp { .. } | IrCallArg::StringOutTemp { .. }
                )
            }) {
                effects.push(ExecutionEffect::ImmediateStore);
            }
            visited_calls.record(CallTarget::of_call(
                call.function_index(),
                call.virtual_dispatch,
                call.virtual_call.as_ref(),
            ));
            collect_callee_effects(
                ir,
                call.function_index(),
                call.virtual_dispatch || call.virtual_call.is_some(),
                effects,
                visited_calls,
            );
            if let Some(receiver) = &call.receiver {
                collect_chandle_effects(ir, receiver, effects, visited_calls);
            }
            if let Some(virtual_call) = &call.virtual_call {
                // A null receiver is a fatal run-time error.
                effects.push(ExecutionEffect::Terminate);
                collect_chandle_effects(ir, &virtual_call.receiver, effects, visited_calls);
            }
            for argument in call.args() {
                collect_argument_effects(ir, argument, effects, visited_calls);
            }
        }
        IrExprKind::Container(operation) => {
            if matches!(
                operation.as_ref(),
                IrContainerExpr::QueuePopFront(_) | IrContainerExpr::QueuePopBack(_)
            ) {
                effects.push(ExecutionEffect::ImmediateStore);
            }
            if let IrContainerExpr::BitStream(stream) = operation.as_ref() {
                collect_bit_stream_effects(ir, stream, effects, visited_calls);
            } else {
                operation.expressions(&mut |child| {
                    collect_expression_effects(ir, child, effects, visited_calls)
                });
            }
        }
        IrExprKind::ObjectQuery(query) => {
            query.expressions(&mut |child| {
                collect_expression_effects(ir, child, effects, visited_calls)
            });
            collect_object_query_effects(ir, query, effects, visited_calls);
        }
        IrExprKind::EnumMethod(query) => {
            query.expressions(&mut |child| {
                collect_expression_effects(ir, child, effects, visited_calls)
            });
        }
        IrExprKind::FixedArrayReduce(reduction) => {
            reduction.expressions(&mut |child| {
                collect_expression_effects(ir, child, effects, visited_calls)
            });
        }
        IrExprKind::Bin { a, b, .. } | IrExprKind::RealBin { a, b, .. } => {
            collect_expression_effects(ir, a, effects, visited_calls);
            collect_expression_effects(ir, b, effects, visited_calls);
        }
        IrExprKind::Un { a, .. }
        | IrExprKind::RealUn { a, .. }
        | IrExprKind::CastToReal { a, .. }
        | IrExprKind::CastToPacked { a }
        | IrExprKind::Resize { a }
        | IrExprKind::Convert { a }
        | IrExprKind::BitStreamCast { a, .. }
        | IrExprKind::ToTwoState { a }
        | IrExprKind::StreamToFixed { a, .. }
        | IrExprKind::PartSel { base: a, .. }
        | IrExprKind::Stream { value: a, .. } => {
            collect_expression_effects(ir, a, effects, visited_calls)
        }
        IrExprKind::Mux { sel, a, b }
        | IrExprKind::ArrayMux { sel, a, b, .. }
        | IrExprKind::StructMux { sel, a, b, .. } => {
            collect_expression_effects(ir, sel, effects, visited_calls);
            collect_expression_effects(ir, a, effects, visited_calls);
            collect_expression_effects(ir, b, effects, visited_calls);
        }
        IrExprKind::UdpEval { inputs: parts, .. }
        | IrExprKind::Predicate { clauses: parts }
        | IrExprKind::Concat { parts }
        | IrExprKind::Replicate { parts, .. } => {
            for part in parts {
                collect_expression_effects(ir, part, effects, visited_calls);
            }
        }
        IrExprKind::Inside { value, items } => {
            collect_expression_effects(ir, value, effects, visited_calls);
            for item in items {
                match item {
                    IrInsideItem::Value(value) => {
                        collect_expression_effects(ir, value, effects, visited_calls)
                    }
                    IrInsideItem::Range { low, high } => {
                        collect_expression_effects(ir, low, effects, visited_calls);
                        collect_expression_effects(ir, high, effects, visited_calls);
                    }
                    IrInsideItem::OpenRange { low, high } => {
                        if let Some(low) = low {
                            collect_expression_effects(ir, low, effects, visited_calls);
                        }
                        if let Some(high) = high {
                            collect_expression_effects(ir, high, effects, visited_calls);
                        }
                    }
                    IrInsideItem::Array(array) => {
                        collect_inside_array_effects(ir, array, effects, visited_calls)
                    }
                    IrInsideItem::Cells(cells) => cells.expressions(&mut |child| {
                        collect_expression_effects(ir, child, effects, visited_calls)
                    }),
                    IrInsideItem::FixedArray { value, .. } => {
                        collect_expression_effects(ir, value, effects, visited_calls)
                    }
                }
            }
        }
        IrExprKind::BitSel { base, idx } => {
            collect_expression_effects(ir, base, effects, visited_calls);
            collect_expression_effects(ir, idx, effects, visited_calls);
        }
        IrExprKind::IdxPartSel {
            base,
            base_idx,
            width_expr,
            ..
        } => {
            collect_expression_effects(ir, base, effects, visited_calls);
            collect_expression_effects(ir, base_idx, effects, visited_calls);
            collect_expression_effects(ir, width_expr, effects, visited_calls);
        }
        IrExprKind::ArrayRead {
            indices, elem_sel, ..
        } => {
            for index in indices {
                collect_expression_effects(ir, index, effects, visited_calls);
            }
            elem_sel.expressions(&mut |index| {
                collect_expression_effects(ir, index, effects, visited_calls)
            });
        }
        IrExprKind::SysFunc(system) => match &**system {
            IrSysFunc::TestPlusArgs { pattern } => {
                pattern.expressions(&mut |expression| {
                    collect_expression_effects(ir, expression, effects, visited_calls)
                });
            }
            IrSysFunc::ValuePlusArgs { format, target } => {
                format.expressions(&mut |expression| {
                    collect_expression_effects(ir, expression, effects, visited_calls)
                });
                match target {
                    crate::sim::ir::IrPlusArgTarget::Packed { lhs, .. }
                    | crate::sim::ir::IrPlusArgTarget::Real { lhs, .. } => {
                        effects.push(ExecutionEffect::ImmediateStore);
                        effects.push(ExecutionEffect::RuntimeService);
                        collect_lhs_expression_effects(ir, lhs, effects, visited_calls)
                    }
                    crate::sim::ir::IrPlusArgTarget::String { .. } => {
                        effects.push(ExecutionEffect::ImmediateStore);
                        effects.push(ExecutionEffect::RuntimeService);
                    }
                    crate::sim::ir::IrPlusArgTarget::Element { read, .. } => {
                        effects.push(ExecutionEffect::ImmediateStore);
                        effects.push(ExecutionEffect::RuntimeService);
                        collect_expression_effects(ir, read, effects, visited_calls);
                    }
                }
            }
            IrSysFunc::CoverageCounts {
                query,
                covered,
                total,
            } => {
                if let Some(record) = query.chandle() {
                    collect_chandle_effects(ir, record, effects, visited_calls);
                }
                effects.push(ExecutionEffect::ImmediateStore);
                for target in [covered, total] {
                    match target {
                        crate::sim::ir::IrPlusArgTarget::Packed { lhs, .. }
                        | crate::sim::ir::IrPlusArgTarget::Real { lhs, .. } => {
                            collect_lhs_expression_effects(ir, lhs, effects, visited_calls)
                        }
                        crate::sim::ir::IrPlusArgTarget::String { .. } => {}
                        crate::sim::ir::IrPlusArgTarget::Element { read, .. } => {
                            effects.push(ExecutionEffect::RuntimeService);
                            collect_expression_effects(ir, read, effects, visited_calls)
                        }
                    }
                }
            }
            IrSysFunc::CoverageApi(call) => {
                effects.push(ExecutionEffect::RuntimeService);
                for arg in &call.args {
                    collect_expression_effects(ir, arg, effects, visited_calls);
                }
                for text in call.strings() {
                    collect_string_effects(ir, text, effects, visited_calls);
                }
            }
            IrSysFunc::System(command) => {
                effects.push(ExecutionEffect::RuntimeService);
                if let Some(command) = command {
                    collect_string_effects(ir, command, effects, visited_calls);
                }
            }
            IrSysFunc::VpiCall { args, .. } => {
                effects.push(ExecutionEffect::RuntimeService);
                effects.push(ExecutionEffect::ImmediateStore);
                effects.push(ExecutionEffect::Terminate);
                for arg in args {
                    collect_expression_effects(ir, arg, effects, visited_calls);
                }
            }
            IrSysFunc::LegacyRandom { seed, args, .. } => {
                effects.push(ExecutionEffect::ImmediateStore);
                effects.push(ExecutionEffect::RuntimeService);
                push_check_effects(ir, effects);
                if let Some(seed) = seed {
                    collect_lhs_expression_effects(ir, seed, effects, visited_calls);
                }
                for arg in args {
                    collect_expression_effects(ir, arg, effects, visited_calls);
                }
            }
            IrSysFunc::Urandom { seed } => {
                effects.push(ExecutionEffect::RuntimeService);
                push_check_effects(ir, effects);
                if let Some(seed) = seed {
                    collect_expression_effects(ir, seed, effects, visited_calls);
                }
            }
            IrSysFunc::UrandomRange { max, min } => {
                effects.push(ExecutionEffect::RuntimeService);
                push_check_effects(ir, effects);
                collect_expression_effects(ir, max, effects, visited_calls);
                if let Some(min) = min {
                    collect_expression_effects(ir, min, effects, visited_calls);
                }
            }
            IrSysFunc::RandJoinPick { lengths, ratio } => {
                effects.push(ExecutionEffect::RuntimeService);
                for length in lengths {
                    collect_expression_effects(ir, length, effects, visited_calls);
                }
                collect_expression_effects(ir, ratio, effects, visited_calls);
            }
            IrSysFunc::Randcase { weights, .. } => {
                effects.push(ExecutionEffect::RuntimeService);
                // A negative signed weight ends the run (S31-D4, S16-D3).
                if weights.iter().any(|weight| weight.signed) {
                    effects.push(ExecutionEffect::Terminate);
                }
                for weight in weights {
                    collect_expression_effects(ir, weight, effects, visited_calls);
                }
            }
            IrSysFunc::RandStep { stream, .. } => {
                effects.push(ExecutionEffect::RuntimeService);
                // An X or Z state value ends the run (S29-D1).
                effects.push(ExecutionEffect::Terminate);
                if let Some(stream) = stream {
                    collect_chandle_effects(ir, stream, effects, visited_calls);
                }
            }
            // Reads of the solver session written by the statements above.
            IrSysFunc::RandCallReady { .. }
            | IrSysFunc::RandValue { .. }
            | IrSysFunc::RandCyclic { .. } => effects.push(ExecutionEffect::RuntimeService),
            IrSysFunc::RandInst { inst, index, .. } => {
                effects.push(ExecutionEffect::RuntimeService);
                for operand in inst.iter().chain(index.iter()) {
                    collect_expression_effects(ir, operand, effects, visited_calls);
                }
            }
            IrSysFunc::Time { .. } | IrSysFunc::Realtime { .. } => {}
            IrSysFunc::Math { args, .. } => {
                for arg in args {
                    collect_expression_effects(ir, arg, effects, visited_calls);
                }
            }
            IrSysFunc::Clog2(value)
            | IrSysFunc::Bits(value)
            | IrSysFunc::BitQuery { arg: value, .. }
            | IrSysFunc::Rtoi(value)
            | IrSysFunc::Itor(value)
            | IrSysFunc::RealToBits(value)
            | IrSysFunc::BitsToReal(value)
            | IrSysFunc::ShortRealToBits(value)
            | IrSysFunc::BitsToShortReal(value) => {
                collect_expression_effects(ir, value, effects, visited_calls)
            }
            IrSysFunc::QFull { q_id, status } => {
                effects.push(ExecutionEffect::ImmediateStore);
                effects.push(ExecutionEffect::RuntimeService);
                collect_expression_effects(ir, q_id, effects, visited_calls);
                collect_lhs_expression_effects(ir, status, effects, visited_calls);
            }
            IrSysFunc::FileOpen { path, mode } => {
                effects.push(ExecutionEffect::RuntimeService);
                collect_string_effects(ir, path, effects, visited_calls);
                if let Some(mode) = mode {
                    collect_string_effects(ir, mode, effects, visited_calls);
                }
            }
            IrSysFunc::FileTell(descriptor) | IrSysFunc::FileEof(descriptor) => {
                effects.push(ExecutionEffect::RuntimeService);
                collect_expression_effects(ir, descriptor, effects, visited_calls)
            }
            IrSysFunc::FileSeek {
                descriptor,
                offset,
                operation,
            } => {
                effects.push(ExecutionEffect::RuntimeService);
                collect_expression_effects(ir, descriptor, effects, visited_calls);
                collect_expression_effects(ir, offset, effects, visited_calls);
                collect_expression_effects(ir, operation, effects, visited_calls);
            }
            IrSysFunc::FileInput(input) => {
                effects.push(ExecutionEffect::RuntimeService);
                match input {
                    crate::sim::ir::IrFileInput::Getc { descriptor } => {
                        collect_expression_effects(ir, descriptor, effects, visited_calls);
                    }
                    crate::sim::ir::IrFileInput::Ungetc {
                        character,
                        descriptor,
                    } => {
                        collect_expression_effects(ir, character, effects, visited_calls);
                        collect_expression_effects(ir, descriptor, effects, visited_calls);
                    }
                    crate::sim::ir::IrFileInput::Gets { descriptor, target }
                    | crate::sim::ir::IrFileInput::Error { descriptor, target } => {
                        effects.push(ExecutionEffect::ImmediateStore);
                        collect_expression_effects(ir, descriptor, effects, visited_calls);
                        match target {
                            crate::sim::ir::IrFileInputTarget::Packed { lhs, .. }
                            | crate::sim::ir::IrFileInputTarget::Real { lhs, .. } => {
                                collect_lhs_expression_effects(ir, lhs, effects, visited_calls);
                            }
                            crate::sim::ir::IrFileInputTarget::String { .. } => {}
                            crate::sim::ir::IrFileInputTarget::Element { read, .. } => {
                                collect_expression_effects(ir, read, effects, visited_calls);
                            }
                        }
                    }
                    crate::sim::ir::IrFileInput::ScanFile {
                        descriptor,
                        format,
                        targets,
                        ..
                    } => {
                        collect_expression_effects(ir, descriptor, effects, visited_calls);
                        collect_scan_text_effects(ir, format, effects, visited_calls);
                        for target in targets {
                            effects.push(ExecutionEffect::ImmediateStore);
                            match target {
                                crate::sim::ir::IrFileInputTarget::Packed { lhs, .. }
                                | crate::sim::ir::IrFileInputTarget::Real { lhs, .. } => {
                                    collect_lhs_expression_effects(ir, lhs, effects, visited_calls);
                                }
                                crate::sim::ir::IrFileInputTarget::String { .. } => {}
                                crate::sim::ir::IrFileInputTarget::Element { read, .. } => {
                                    collect_expression_effects(ir, read, effects, visited_calls);
                                }
                            }
                        }
                    }
                    crate::sim::ir::IrFileInput::ScanString {
                        source,
                        format,
                        targets,
                        ..
                    } => {
                        collect_scan_text_effects(ir, source, effects, visited_calls);
                        collect_scan_text_effects(ir, format, effects, visited_calls);
                        for target in targets {
                            effects.push(ExecutionEffect::ImmediateStore);
                            match target {
                                crate::sim::ir::IrFileInputTarget::Packed { lhs, .. }
                                | crate::sim::ir::IrFileInputTarget::Real { lhs, .. } => {
                                    collect_lhs_expression_effects(ir, lhs, effects, visited_calls);
                                }
                                crate::sim::ir::IrFileInputTarget::String { .. } => {}
                                crate::sim::ir::IrFileInputTarget::Element { read, .. } => {
                                    collect_expression_effects(ir, read, effects, visited_calls);
                                }
                            }
                        }
                    }
                    crate::sim::ir::IrFileInput::Read {
                        descriptor,
                        target,
                        start,
                        count,
                    } => {
                        effects.push(ExecutionEffect::ImmediateStore);
                        // A descriptor that is not open ends the run (S26-D2).
                        effects.push(ExecutionEffect::Terminate);
                        collect_expression_effects(ir, descriptor, effects, visited_calls);
                        if let Some(start) = start {
                            collect_expression_effects(ir, start, effects, visited_calls);
                        }
                        if let Some(count) = count {
                            collect_expression_effects(ir, count, effects, visited_calls);
                        }
                        match target {
                            crate::sim::ir::IrFileReadTarget::Packed { lhs, .. } => {
                                collect_lhs_expression_effects(ir, lhs, effects, visited_calls);
                            }
                            crate::sim::ir::IrFileReadTarget::Element { read, .. } => {
                                collect_expression_effects(ir, read, effects, visited_calls);
                            }
                            crate::sim::ir::IrFileReadTarget::Array { .. }
                            | crate::sim::ir::IrFileReadTarget::Container { .. } => {}
                        }
                    }
                }
            }
            IrSysFunc::Sampled(call) => {
                collect_expression_effects(ir, &call.argument, effects, visited_calls);
            }
        },
        IrExprKind::LocalRead(name) => {
            collect_native_access_effects(ir, name, effects, visited_calls)
        }
        IrExprKind::FixedValueCompare { left, right, .. } => {
            collect_fixed_value_effects(ir, left, effects, visited_calls);
            collect_fixed_value_effects(ir, right, effects, visited_calls);
        }
        IrExprKind::FixedStream { selector, .. } => {
            collect_stream_selector_effects(ir, selector, effects, visited_calls)
        }
        IrExprKind::FixedImageStream {
            image,
            fallback,
            selector,
            ..
        } => {
            collect_expression_effects(ir, image, effects, visited_calls);
            collect_expression_effects(ir, fallback, effects, visited_calls);
            collect_stream_selector_effects(ir, selector, effects, visited_calls)
        }
        IrExprKind::EventTriggered(event) => {
            collect_event_effects(ir, event, effects, visited_calls)
        }
        IrExprKind::Const(_)
        | IrExprKind::SigRead(_)
        | IrExprKind::FormalRead(_)
        | IrExprKind::Fill(_)
        | IrExprKind::UdpState(_)
        | IrExprKind::RuntimeQuery(_)
        | IrExprKind::FixedArrayCompare { .. }
        | IrExprKind::Verbatim { .. } => {}
    }
}

fn collect_event_effects(
    ir: &IrModel,
    event: &IrEventRef,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    if let IrEventRef::Handle(handle) = event {
        collect_chandle_effects(ir, handle, effects, visited_calls);
    } else {
        event.expressions(&mut |index| {
            collect_expression_effects(ir, index, effects, visited_calls)
        });
    }
}

fn collect_object_statement_effects(
    ir: &IrModel,
    statement: &IrObjectStmt,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    match statement {
        IrObjectStmt::StaticEffectCheck { .. } => effects.push(ExecutionEffect::RuntimeService),
        IrObjectStmt::StringPrint(value)
        | IrObjectStmt::StringAssign(_, value)
        | IrObjectStmt::StringAssignLocal(_, value) => {
            collect_string_effects(ir, value, effects, visited_calls)
        }
        IrObjectStmt::ChandleDeclareLocal(_, value)
        | IrObjectStmt::ChandleDeclareShared(_, value) => {
            if let Some(value) = value {
                collect_chandle_effects(ir, value, effects, visited_calls);
            }
        }
        IrObjectStmt::ChandleAssign(_, value) | IrObjectStmt::ChandleAssignLocal(_, value) => {
            collect_chandle_effects(ir, value, effects, visited_calls)
        }
        // A null receiver ends the simulation (SV 8.4), here and below.
        IrObjectStmt::SemaphorePut(receiver, keys) | IrObjectStmt::SemaphoreGet(receiver, keys) => {
            visited_calls.push_checked_exit(effects);
            collect_chandle_effects(ir, receiver, effects, visited_calls);
            collect_expression_effects(ir, keys, effects, visited_calls);
        }
        IrObjectStmt::MailboxAssign(_, value) | IrObjectStmt::MailboxAssignLocal(_, value) => {
            collect_mailbox_expr_effects(ir, value, effects, visited_calls)
        }
        IrObjectStmt::MailboxPut(_, mailbox, value, try_put)
        | IrObjectStmt::MailboxPutLocal(_, mailbox, value, try_put) => {
            collect_chandle_effects(ir, mailbox, effects, visited_calls);
            collect_mailbox_value_effects(ir, value, effects, visited_calls);
            if *try_put {
                visited_calls.push_checked_exit(effects);
            } else {
                effects.push(ExecutionEffect::Suspend);
                effects.push(ExecutionEffect::Terminate);
            }
        }
        IrObjectStmt::MailboxTryPut(_, mailbox, value)
        | IrObjectStmt::MailboxTryPutLocal(_, mailbox, value) => {
            visited_calls.push_checked_exit(effects);
            collect_chandle_effects(ir, mailbox, effects, visited_calls);
            collect_mailbox_value_effects(ir, value, effects, visited_calls);
        }
        IrObjectStmt::MailboxGet(_, mailbox, _, _)
        | IrObjectStmt::MailboxGetLocal(_, mailbox, _, _) => {
            collect_chandle_effects(ir, mailbox, effects, visited_calls);
            // Both get and peek are blocking mailbox tasks when their queue
            // is empty; peek only changes whether the delivered message is
            // removed after the wait succeeds.
            effects.push(ExecutionEffect::Suspend);
            effects.push(ExecutionEffect::Terminate);
        }
        IrObjectStmt::MailboxTryGet(_, mailbox, _, _)
        | IrObjectStmt::MailboxTryGetLocal(_, mailbox, _, _) => {
            visited_calls.push_checked_exit(effects);
            collect_chandle_effects(ir, mailbox, effects, visited_calls);
        }
        // Kill may cancel the caller; any control or random method through a
        // null handle ends the simulation (SV 8.4).
        IrObjectStmt::ProcessControl { .. } | IrObjectStmt::ProcessRandom { .. } => {
            effects.push(ExecutionEffect::Terminate);
            if let IrObjectStmt::ProcessRandom { op, .. } = statement {
                match op {
                    crate::sim::ir::IrProcessRandom::Seed(seed) => {
                        collect_expression_effects(ir, seed, effects, visited_calls)
                    }
                    crate::sim::ir::IrProcessRandom::SetState(state) => {
                        collect_string_effects(ir, state, effects, visited_calls)
                    }
                }
            }
        }
        // A null receiver ends the simulation (SV 8.4).
        IrObjectStmt::ObjectRandom { target, op } => {
            effects.push(ExecutionEffect::Terminate);
            collect_chandle_effects(ir, target, effects, visited_calls);
            match op {
                crate::sim::ir::IrProcessRandom::Seed(seed) => {
                    collect_expression_effects(ir, seed, effects, visited_calls)
                }
                crate::sim::ir::IrProcessRandom::SetState(state) => {
                    collect_string_effects(ir, state, effects, visited_calls)
                }
            }
        }
        IrObjectStmt::ProcessDeclareLocal(_, _)
        | IrObjectStmt::ProcessAssign(_, _)
        | IrObjectStmt::ProcessAssignLocal(_, _)
        | IrObjectStmt::ProcessAwait(_) => {}
        IrObjectStmt::StringPutc(..)
        | IrObjectStmt::StringItoa(..)
        | IrObjectStmt::StringRealtoa(..)
        | IrObjectStmt::StringPutcLocal(..)
        | IrObjectStmt::StringItoaLocal(..)
        | IrObjectStmt::StringRealtoaLocal(..) => {}
    }
}

fn collect_inside_array_effects(
    ir: &IrModel,
    array: &IrInsideArray,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    if let IrInsideArray::Value { element, .. } = array {
        collect_chandle_effects(ir, element, effects, visited_calls);
    }
}

fn collect_object_query_effects(
    ir: &IrModel,
    query: &IrObjectQuery,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    match query {
        IrObjectQuery::StringLen(value)
        | IrObjectQuery::StringCapture(value)
        | IrObjectQuery::StringGetc(value, _)
        | IrObjectQuery::StringAtoi(value, _)
        | IrObjectQuery::StringAtoreal(value)
        | IrObjectQuery::StringPacked(value)
        | IrObjectQuery::StringDigest(value) => {
            collect_string_effects(ir, value, effects, visited_calls)
        }
        IrObjectQuery::StringCompare(a, b, _) => {
            collect_string_effects(ir, a, effects, visited_calls);
            collect_string_effects(ir, b, effects, visited_calls);
        }
        IrObjectQuery::StringInside { value, items } => {
            collect_string_effects(ir, value, effects, visited_calls);
            for item in items {
                match item {
                    IrStringInsideItem::Value(value) => {
                        collect_string_effects(ir, value, effects, visited_calls)
                    }
                    IrStringInsideItem::Array(array) => {
                        collect_inside_array_effects(ir, array, effects, visited_calls)
                    }
                    IrStringInsideItem::Range { low, high } => {
                        collect_string_effects(ir, low, effects, visited_calls);
                        collect_string_effects(ir, high, effects, visited_calls);
                    }
                }
            }
        }
        IrObjectQuery::HandleCapture(handle) | IrObjectQuery::EventTriggerCount(handle) => {
            collect_chandle_effects(ir, handle, effects, visited_calls)
        }
        IrObjectQuery::EventCapture(event) => {
            if let crate::sim::ir::IrEventRef::Array { indices, .. } = event {
                for index in indices {
                    collect_expression_effects(ir, index, effects, visited_calls);
                }
            }
        }
        IrObjectQuery::HandleInside { handle, array } => {
            collect_chandle_effects(ir, handle, effects, visited_calls);
            collect_inside_array_effects(ir, array, effects, visited_calls);
        }
        IrObjectQuery::ChandleEq(a, b) => {
            collect_chandle_effects(ir, a, effects, visited_calls);
            collect_chandle_effects(ir, b, effects, visited_calls);
        }
        IrObjectQuery::ClassKey(handle) => {
            collect_chandle_effects(ir, handle, effects, visited_calls)
        }
        // A null or unbound handle is a fatal run-time error (SV 25.9).
        IrObjectQuery::VirtualInterfaceInstance { handle, .. } => {
            effects.push(ExecutionEffect::Terminate);
            collect_chandle_effects(ir, handle, effects, visited_calls);
        }
        IrObjectQuery::Coverage(query) => {
            if let Some(record) = query.chandle() {
                collect_chandle_effects(ir, record, effects, visited_calls);
            }
        }
        IrObjectQuery::SemaphoreTryGet(receiver, keys) => {
            visited_calls.push_checked_exit(effects);
            collect_chandle_effects(ir, receiver, effects, visited_calls);
            collect_expression_effects(ir, keys, effects, visited_calls);
        }
        IrObjectQuery::MailboxNum(mailbox) => {
            visited_calls.push_checked_exit(effects);
            collect_chandle_effects(ir, mailbox, effects, visited_calls);
            effects.push(ExecutionEffect::RuntimeService);
        }
        IrObjectQuery::MailboxTryPut { mailbox, value } => {
            visited_calls.push_checked_exit(effects);
            collect_chandle_effects(ir, mailbox, effects, visited_calls);
            collect_mailbox_value_effects(ir, value, effects, visited_calls);
            effects.push(ExecutionEffect::RuntimeService);
        }
        IrObjectQuery::MailboxTryGet { mailbox, .. } => {
            visited_calls.push_checked_exit(effects);
            collect_chandle_effects(ir, mailbox, effects, visited_calls);
            effects.push(ExecutionEffect::RuntimeService);
        }
        IrObjectQuery::MailboxEq(a, b) => {
            collect_mailbox_expr_effects(ir, a, effects, visited_calls);
            collect_mailbox_expr_effects(ir, b, effects, visited_calls);
        }
        IrObjectQuery::ProcessEq(_, _) => {}
        // A null handle ends the simulation (SV 8.4).
        IrObjectQuery::ProcessStatus(_) => effects.push(ExecutionEffect::Terminate),
        IrObjectQuery::ArrayQuery(query) => {
            effects.push(ExecutionEffect::RuntimeService);
            if let IrArrayQueryTarget::String { value, .. } = &query.target {
                collect_string_effects(ir, value, effects, visited_calls);
            }
        }
    }
}

fn collect_mailbox_value_effects(
    ir: &IrModel,
    value: &IrMailboxValue,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    match value {
        IrMailboxValue::Packed { value, .. }
        | IrMailboxValue::Real { value, .. }
        | IrMailboxValue::StringLiteral(value) => {
            collect_expression_effects(ir, value, effects, visited_calls)
        }
        IrMailboxValue::String(value) => collect_string_effects(ir, value, effects, visited_calls),
        IrMailboxValue::Handle(value) => collect_chandle_effects(ir, value, effects, visited_calls),
        IrMailboxValue::Typed { value, .. } => {
            collect_mailbox_value_effects(ir, value, effects, visited_calls)
        }
        // A lexical native value read by the runtime's deep copy.
        IrMailboxValue::Native { .. } => {}
    }
}

fn collect_mailbox_expr_effects(
    ir: &IrModel,
    value: &IrMailboxExpr,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    match value {
        IrMailboxExpr::Read(value) => collect_chandle_effects(ir, value, effects, visited_calls),
        IrMailboxExpr::New { bound, .. } => {
            collect_expression_effects(ir, bound, effects, visited_calls)
        }
        IrMailboxExpr::Null => {}
    }
}

/// Effects of every operand of a runtime-sized bit stream, including its
/// string segments.
fn collect_bit_stream_effects(
    ir: &IrModel,
    stream: &crate::sim::ir::IrBitStream,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    for segment in &stream.segments {
        match segment {
            crate::sim::ir::IrStreamSegment::String(value) => {
                collect_string_effects(ir, value, effects, visited_calls)
            }
            crate::sim::ir::IrStreamSegment::Nested(inner) => {
                collect_bit_stream_effects(ir, inner, effects, visited_calls)
            }
            crate::sim::ir::IrStreamSegment::Packed(_)
            | crate::sim::ir::IrStreamSegment::Container { .. }
            | crate::sim::ir::IrStreamSegment::FixedArray(_) => {}
        }
    }
    stream.expressions(&mut |expression| {
        collect_expression_effects(ir, expression, effects, visited_calls)
    });
}

/// Effects of scan source or format text (`IrPlusArgText`).
fn collect_scan_text_effects(
    ir: &IrModel,
    text: &crate::sim::ir::IrPlusArgText,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    match text {
        crate::sim::ir::IrPlusArgText::Literal(_) => {}
        crate::sim::ir::IrPlusArgText::Dynamic(text) => {
            collect_string_effects(ir, text, effects, visited_calls)
        }
        crate::sim::ir::IrPlusArgText::Packed(value) => {
            collect_expression_effects(ir, value, effects, visited_calls)
        }
    }
}

fn collect_string_effects(
    ir: &IrModel,
    value: &IrStringExpr,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    match value {
        IrStringExpr::BitStream { stream, .. } => {
            collect_bit_stream_effects(ir, stream, effects, visited_calls)
        }
        IrStringExpr::Conditional {
            predicate,
            then,
            otherwise,
        } => {
            collect_expression_effects(ir, predicate, effects, visited_calls);
            collect_string_effects(ir, then, effects, visited_calls);
            collect_string_effects(ir, otherwise, effects, visited_calls);
        }
        IrStringExpr::Call {
            function,
            args,
            receiver,
            virtual_dispatch,
            ..
        } => {
            if let Some(receiver) = receiver {
                collect_chandle_effects(ir, receiver, effects, visited_calls);
            }
            effects.push(ExecutionEffect::RuntimeService);
            visited_calls.record(CallTarget::of_call(*function, *virtual_dispatch, None));
            collect_callee_effects(ir, *function, *virtual_dispatch, effects, visited_calls);
            for argument in args {
                collect_expression_effects(ir, argument, effects, visited_calls);
            }
        }
        IrStringExpr::TypedCall {
            function,
            args,
            receiver,
            virtual_dispatch,
            ..
        } => {
            if let Some(receiver) = receiver {
                collect_chandle_effects(ir, receiver, effects, visited_calls);
            }
            effects.push(ExecutionEffect::RuntimeService);
            visited_calls.record(CallTarget::of_call(*function, *virtual_dispatch, None));
            collect_callee_effects(ir, *function, *virtual_dispatch, effects, visited_calls);
            for argument in args {
                collect_argument_effects(ir, argument, effects, visited_calls);
            }
        }
        IrStringExpr::Concat(parts) => {
            for part in parts {
                collect_string_effects(ir, part, effects, visited_calls);
            }
        }
        IrStringExpr::Repeat(value, count) => {
            collect_string_effects(ir, value, effects, visited_calls);
            collect_expression_effects(ir, count, effects, visited_calls);
        }
        IrStringExpr::FromPacked(value) => {
            collect_expression_effects(ir, value, effects, visited_calls)
        }
        IrStringExpr::Case(value, _) => collect_string_effects(ir, value, effects, visited_calls),
        // Pattern formatting only reads its source.
        IrStringExpr::Pattern(pattern) => match &pattern.source {
            crate::sim::ir::IrPatternSource::Packed(value) => {
                collect_expression_effects(ir, value, effects, visited_calls)
            }
            crate::sim::ir::IrPatternSource::Handle(value) => {
                collect_chandle_effects(ir, value, effects, visited_calls)
            }
            crate::sim::ir::IrPatternSource::Container(_) => {}
            crate::sim::ir::IrPatternSource::Cells(cells) => cells.expressions(&mut |child| {
                collect_expression_effects(ir, child, effects, visited_calls)
            }),
        },
        IrStringExpr::Substr(value, first, last) => {
            collect_string_effects(ir, value, effects, visited_calls);
            collect_expression_effects(ir, first, effects, visited_calls);
            collect_expression_effects(ir, last, effects, visited_calls);
        }
        IrStringExpr::ContainerGet { index, .. } => {
            collect_expression_effects(ir, index, effects, visited_calls)
        }
        IrStringExpr::ContainerGetNested { indices, .. } => {
            for index in indices {
                collect_expression_effects(ir, index, effects, visited_calls);
            }
        }
        IrStringExpr::AssociativeGet { key, .. } => {
            collect_string_effects(ir, key, effects, visited_calls)
        }
        IrStringExpr::QueuePop { .. } => effects.push(ExecutionEffect::ImmediateStore),
        IrStringExpr::EnumName { receiver, members } => {
            collect_expression_effects(ir, receiver, effects, visited_calls);
            for member in members {
                collect_expression_effects(ir, &member.value, effects, visited_calls);
            }
        }
        IrStringExpr::Format { format, args, .. } => {
            collect_string_effects(ir, format, effects, visited_calls);
            for arg in args {
                match arg {
                    crate::sim::ir::IrDisplayArg::Packed(value)
                    | crate::sim::ir::IrDisplayArg::Real(value)
                    | crate::sim::ir::IrDisplayArg::Strength(value) => {
                        collect_expression_effects(ir, value, effects, visited_calls)
                    }
                    crate::sim::ir::IrDisplayArg::String(value)
                    | crate::sim::ir::IrDisplayArg::Text(value) => {
                        collect_string_effects(ir, value, effects, visited_calls)
                    }
                }
            }
        }
        IrStringExpr::RandomState => effects.push(ExecutionEffect::RuntimeService),
        // A null handle ends the simulation (SV 8.4).
        IrStringExpr::ProcessRandState(_) => {
            effects.push(ExecutionEffect::RuntimeService);
            visited_calls.push_checked_exit(effects);
        }
        IrStringExpr::ObjectRandState(target) => {
            effects.push(ExecutionEffect::RuntimeService);
            collect_chandle_effects(ir, target, effects, visited_calls);
        }
        IrStringExpr::LocalRead(name) => {
            collect_native_access_effects(ir, name, effects, visited_calls)
        }
        IrStringExpr::CoverageText(query) => {
            if let Some(record) = query.chandle() {
                collect_chandle_effects(ir, record, effects, visited_calls);
            }
        }
        IrStringExpr::Literal(_) | IrStringExpr::Read(_) | IrStringExpr::FormalRead(_) => {}
    }
}

fn collect_chandle_effects(
    ir: &IrModel,
    value: &IrChandleExpr,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    match value {
        IrChandleExpr::Conditional {
            predicate,
            then,
            otherwise,
        } => {
            collect_expression_effects(ir, predicate, effects, visited_calls);
            collect_chandle_effects(ir, then, effects, visited_calls);
            collect_chandle_effects(ir, otherwise, effects, visited_calls);
        }
        IrChandleExpr::Construct(index) => {
            // Constructor bodies are separately typed; allocation remains an
            // observable runtime operation even when its handle is discarded.
            effects.push(ExecutionEffect::RuntimeService);
            if let Some(allocation) = ir.class_allocations.get(*index) {
                // A recursive constructor call must not recurse in this analysis.
                if visited_calls.allocations.insert(*index) {
                    collect_effects(ir, &allocation.body, effects, visited_calls);
                }
            }
        }
        IrChandleExpr::LocalRead(name) => {
            collect_native_access_effects(ir, name, effects, visited_calls)
        }
        IrChandleExpr::CopyClass { source, .. } => {
            // Allocation is observable even when the copy is discarded.
            effects.push(ExecutionEffect::RuntimeService);
            collect_chandle_effects(ir, source, effects, visited_calls);
        }
        IrChandleExpr::SemaphoreNew(index) => {
            effects.push(ExecutionEffect::RuntimeService);
            collect_expression_effects(ir, index, effects, visited_calls)
        }
        IrChandleExpr::ContainerGet { index, .. } => {
            collect_expression_effects(ir, index, effects, visited_calls)
        }
        IrChandleExpr::ContainerGetNested { indices, .. } => {
            for index in indices {
                collect_expression_effects(ir, index, effects, visited_calls);
            }
        }
        IrChandleExpr::AssociativeGet { key, .. } => {
            collect_string_effects(ir, key, effects, visited_calls)
        }
        IrChandleExpr::EventEntry { index, key, .. } => {
            effects.push(ExecutionEffect::ImmediateStore);
            if let Some(index) = index {
                collect_expression_effects(ir, index, effects, visited_calls);
            }
            if let Some(key) = key {
                collect_string_effects(ir, key, effects, visited_calls);
            }
        }
        IrChandleExpr::QueuePop { .. } | IrChandleExpr::NbaHold => {
            effects.push(ExecutionEffect::ImmediateStore)
        }
        IrChandleExpr::Required { handle, .. }
        | IrChandleExpr::VirtualInterfaceNested { handle, .. } => {
            // A null handle is a fatal run-time error: the process stops
            // after the statement instead of running on.
            effects.push(ExecutionEffect::Terminate);
            collect_chandle_effects(ir, handle, effects, visited_calls);
        }
        // The method it is the receiver of leaves at once.
        IrChandleExpr::RequiredSynchronization { handle, .. } => {
            collect_chandle_effects(ir, handle, effects, visited_calls)
        }
        IrChandleExpr::Mailbox(mailbox) => {
            collect_mailbox_expr_effects(ir, mailbox, effects, visited_calls)
        }
        IrChandleExpr::EventObject(event) => {
            collect_event_effects(ir, event, effects, visited_calls)
        }
        IrChandleExpr::WaitedEvent(event) => {
            visited_calls.push_checked_exit(effects);
            collect_event_effects(ir, event, effects, visited_calls)
        }
        IrChandleExpr::Call {
            function,
            args,
            receiver,
            virtual_dispatch,
            ..
        } => {
            if let Some(receiver) = receiver {
                collect_chandle_effects(ir, receiver, effects, visited_calls);
            }
            effects.push(ExecutionEffect::RuntimeService);
            if args.iter().any(|arg| {
                matches!(
                    arg,
                    IrCallArg::OutTemp { .. } | IrCallArg::StringOutTemp { .. }
                )
            }) {
                effects.push(ExecutionEffect::ImmediateStore);
            }
            visited_calls.record(CallTarget::of_call(*function, *virtual_dispatch, None));
            collect_callee_effects(ir, *function, *virtual_dispatch, effects, visited_calls);
            for argument in args {
                collect_argument_effects(ir, argument, effects, visited_calls);
            }
        }
        _ => {}
    }
}

fn collect_lhs_expression_effects(
    ir: &IrModel,
    lhs: &IrLhs,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    match lhs {
        IrLhs::PackedSelect { target, steps, .. } => {
            collect_lhs_expression_effects(ir, target, effects, visited_calls);
            for step in steps {
                collect_expression_effects(ir, &step.base, effects, visited_calls);
            }
        }
        IrLhs::TaggedSelect { target, steps, .. } => {
            effects.push(ExecutionEffect::RuntimeService);
            collect_lhs_expression_effects(ir, target, effects, visited_calls);
            for step in steps {
                collect_expression_effects(ir, &step.selection.base, effects, visited_calls);
            }
        }
        IrLhs::Bit(_, index, _) => collect_expression_effects(ir, index, effects, visited_calls),
        IrLhs::IdxPart(_, base, width, ..) => {
            collect_expression_effects(ir, base, effects, visited_calls);
            collect_expression_effects(ir, width, effects, visited_calls);
        }
        IrLhs::ArrayElem {
            indices, elem_sel, ..
        } => {
            for index in indices {
                collect_expression_effects(ir, index, effects, visited_calls);
            }
            elem_sel.expressions(&mut |index| {
                collect_expression_effects(ir, index, effects, visited_calls)
            });
        }
        IrLhs::Stream { parts, .. } => {
            for (part, _) in parts {
                collect_lhs_expression_effects(ir, part, effects, visited_calls);
            }
        }
        IrLhs::WholeRef { addr, .. } => {
            collect_native_access_effects(ir, addr, effects, visited_calls)
        }
        IrLhs::Ref { bit, .. } => {
            if let Some(bit) = bit {
                collect_expression_effects(ir, bit, effects, visited_calls);
            }
        }
        IrLhs::Whole(_) | IrLhs::Part(..) => {}
    }
}

fn collect_fixed_value_effects(
    ir: &IrModel,
    value: &crate::sim::ir::IrFixedValue,
    effects: &mut EffectSet,
    visited_calls: &mut CallVisits,
) {
    use crate::sim::ir::IrFixedValue;
    value.expressions(&mut |child| collect_expression_effects(ir, child, effects, visited_calls));
    match value {
        IrFixedValue::Call { call, .. } => {
            visited_calls.record(CallTarget::of_call(call.function_index(), false, None));
            collect_callee_effects(ir, call.function_index(), false, effects, visited_calls)
        }
        IrFixedValue::Conditional { left, right, .. } => {
            collect_fixed_value_effects(ir, left, effects, visited_calls);
            collect_fixed_value_effects(ir, right, effects, visited_calls);
        }
        IrFixedValue::Stream { parts, .. } => {
            for part in parts {
                collect_fixed_value_effects(ir, part, effects, visited_calls);
            }
        }
        IrFixedValue::BitStream { stream, .. } => {
            collect_bit_stream_effects(ir, stream, effects, visited_calls)
        }
        IrFixedValue::Array(_)
        | IrFixedValue::Dense(_)
        | IrFixedValue::ValueItems { .. }
        | IrFixedValue::Packed { .. }
        | IrFixedValue::Selected { .. } => {}
        IrFixedValue::Convert { value, .. } => {
            collect_fixed_value_effects(ir, value, effects, visited_calls)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::sim::ir::{IrDependency, IrModelParts, IrProcess, IrSignal, IrType};

    /// The execution model of one process that no VPI application can reach.
    fn execution(shape: IrShape, body: Vec<IrStmt>) -> ExecutionModel {
        execution_of(shape, body, false)
    }

    fn execution_of(shape: IrShape, body: Vec<IrStmt>, vpi_catalog: bool) -> ExecutionModel {
        let signals = match &shape {
            IrShape::SensLoop { reads } => reads
                .iter()
                .map(|dependency| {
                    let name = dependency
                        .scalar_name()
                        .expect("unit sensitivity tests use scalar dependencies");
                    IrSignal::new(
                        name.to_owned(),
                        None,
                        IrType::packed(1, false).unwrap(),
                        None,
                    )
                    .unwrap()
                })
                .collect(),
            _ => Vec::new(),
        };
        let process = IrProcess::new("p0".into(), "top.p".into(), shape, vec![], body);
        let mut ir = IrModel::from_parts(
            "top".into(),
            1,
            IrModelParts {
                signals,
                processes: vec![process],
                spawns: vec!["p0".into()],
                ..IrModelParts::default()
            },
        )
        .unwrap();
        ir.vpi_catalog = vpi_catalog;
        ExecutionModel::lower(ir).unwrap()
    }

    #[test]
    fn fixed_array_reduction_effects_include_calls_in_source_and_map() {
        use crate::sim::ir::{
            IrCallExpr, IrContainerReduction, IrDepth, IrFixedArrayReduction,
            IrFixedArrayReductionSource,
        };
        let call = |width| {
            IrExpr::new(
                IrExprKind::CallFn(Box::new(IrCallExpr::new(0, vec![], IrDepth::PROC, false))),
                width,
                false,
                None,
            )
        };
        let mut model = IrModel::new("fold_effects".into(), 1).unwrap();
        model.funcs.push(crate::sim::ir::IrFunc::new(
            "helper".into(),
            Some(IrType::packed(8, false).unwrap()),
            vec![],
            vec![],
            vec![],
            vec![],
        ));
        model.arrays.push(
            crate::sim::ir::IrArray::new(
                "G_source".into(),
                "source".into(),
                8,
                false,
                vec![(0, 0)],
            )
            .unwrap(),
        );
        for source_call in [false, true] {
            let value = IrExpr::new(IrExprKind::LocalRead("item".into()), 8, false, None);
            let expression = IrExpr::new(
                IrExprKind::FixedArrayReduce(Box::new(IrFixedArrayReduction {
                    source: if source_call {
                        IrFixedArrayReductionSource::Value(Box::new(call(8)))
                    } else {
                        IrFixedArrayReductionSource::Array(0)
                    },
                    operation: IrContainerReduction::Sum,
                    left: 0,
                    right: 0,
                    element_width: 8,
                    element_signed: false,
                    element_two_state: false,
                    item_name: "item".into(),
                    index_name: "index".into(),
                    value: if source_call { value } else { call(8) },
                })),
                8,
                false,
                None,
            );
            model.validate_expr(&expression, None).unwrap();
            let mut effects = EffectSet::default();
            collect_expression_effects(
                &model,
                &expression,
                &mut effects,
                &mut CallVisits::summarized(&EffectSummaries::new(&model)),
            );
            assert!(effects
                .into_vec()
                .contains(&ExecutionEffect::RuntimeService));
        }
    }

    #[test]
    fn sensitivity_loop_resumes_its_owned_entry_block() {
        let model = execution(
            IrShape::SensLoop {
                reads: vec![IrDependency::scalar("a")],
            },
            vec![IrStmt::Nop],
        );
        let process = &model.processes()[0];
        assert_eq!(process.blocks.len(), 1);
        assert_eq!(process.blocks[0].operations, vec![IrStmt::Nop]);
        assert_eq!(
            process.blocks[0].terminator,
            ExecutionTerminator::Suspend {
                trigger: TriggerPlan::Signals(vec![IrDependency::scalar("a")]),
                resume: 0,
                region: ScheduleRegion::Active,
            }
        );
        let sites = model.analysis().sites(CoroutineId::Process(0)).unwrap();
        assert_eq!(sites.len(), 1);
        assert!(matches!(
            sites.values().next().unwrap().operation(),
            SuspensionOperation::ProcessTrigger
        ));
    }

    #[test]
    fn lowering_preserves_source_process_origin() {
        let origin = Origin::Source {
            path: "counter.sv".into(),
            line: 12,
            column: 5,
            end_line: 14,
            end_column: 8,
            logical: None,
        };
        let process = IrProcess::new_with_origin(
            "p0".into(),
            "top.p".into(),
            IrShape::RunOnce,
            vec![],
            vec![IrStmt::Nop],
            origin.clone(),
        );
        let ir = IrModel::from_parts(
            "top".into(),
            1,
            IrModelParts {
                processes: vec![process],
                spawns: vec!["p0".into()],
                ..IrModelParts::default()
            },
        )
        .unwrap();

        let model = ExecutionModel::lower(ir).unwrap();
        assert_eq!(model.processes()[0].origin, origin);
    }

    #[test]
    fn effects_distinguish_blocking_nba_and_inertial_updates() {
        use crate::sim::ir::{IrConst, IrExpr, IrExprKind, IrLhs, IrSignal, IrType};
        let constant = IrConst::packed(vec![0], vec![], vec![], 1, false, None).unwrap();
        let rhs = IrExpr::try_new(IrExprKind::Const(constant), 1, false, None).unwrap();
        let process = IrProcess::new(
            "p0".into(),
            "top.p".into(),
            IrShape::RunOnce,
            vec![],
            vec![
                IrStmt::Assign {
                    lhs: IrLhs::Whole(0),
                    rhs: rhs.clone(),
                    nba: false,
                },
                IrStmt::Assign {
                    lhs: IrLhs::Whole(0),
                    rhs: rhs.clone(),
                    nba: true,
                },
                IrStmt::InertialAssign {
                    lhs: IrLhs::Whole(0),
                    rhs,
                    delay: crate::sim::ir::IrInertialDelay::Constant(
                        crate::sim::ir::IrTransitionDelay::uniform(3),
                    ),
                },
            ],
        );
        let ir = IrModel::from_parts(
            "top".into(),
            1,
            IrModelParts {
                signals: vec![IrSignal::new(
                    "s".into(),
                    Some("top.s".into()),
                    IrType::packed(1, false).unwrap(),
                    None,
                )
                .unwrap()],
                processes: vec![process],
                spawns: vec!["p0".into()],
                ..IrModelParts::default()
            },
        )
        .unwrap();
        let model = ExecutionModel::lower(ir).unwrap();
        let effects = &model.processes()[0].effects;
        assert!(effects.contains(&ExecutionEffect::ImmediateStore));
        assert!(effects.contains(&ExecutionEffect::EnqueueUpdate(
            ScheduleRegion::NonblockingAssign
        )));
        assert!(effects.contains(&ExecutionEffect::EnqueueUpdate(ScheduleRegion::Active)));
        assert!(!effects.contains(&ExecutionEffect::Suspend));
    }

    #[test]
    fn a_callback_of_an_application_may_end_the_run_in_a_forking_process() {
        use crate::sim::ir::IrJoinKind;

        let terminates = |statement: IrStmt, vpi_catalog| {
            execution_of(IrShape::RunOnce, vec![statement], vpi_catalog).processes()[0]
                .effects
                .contains(&ExecutionEffect::Terminate)
        };
        let fork = || IrStmt::Fork {
            join_kind: IrJoinKind::None,
            branches: vec![("branch".into(), "top.branch".into())],
            target: None,
        };
        assert!(terminates(fork(), true));
        assert!(!terminates(fork(), false));
        assert!(terminates(IrStmt::DisableFork, true));
        assert!(!terminates(IrStmt::DisableFork, false));
        let display = || IrStmt::Display {
            fmt: String::new(),
            args: Vec::new(),
            newline: true,
            default_radix: crate::sim::ir::IrDisplayRadix::Decimal,
        };
        assert!(terminates(display(), true));
        assert!(!terminates(display(), false));
    }

    #[test]
    fn effects_include_join_suspension_and_object_runtime_work() {
        use crate::sim::ir::{IrJoinKind, IrObjectStmt, IrStringExpr};

        let model = execution(
            IrShape::RunOnce,
            vec![
                IrStmt::Fork {
                    join_kind: IrJoinKind::Any,
                    branches: vec![("branch".into(), "top.branch".into())],
                    target: None,
                },
                IrStmt::Object(Box::new(IrObjectStmt::StringPrint(IrStringExpr::Literal(
                    b"message".to_vec(),
                )))),
            ],
        );

        assert_eq!(
            model.processes()[0].effects,
            vec![
                ExecutionEffect::ImmediateStore,
                ExecutionEffect::Suspend,
                ExecutionEffect::Spawn,
                ExecutionEffect::RuntimeService,
            ]
        );
    }

    #[test]
    fn termination_effects_cover_runtime_exit_inventory() {
        use crate::sim::ir::{
            IrActivationTarget, IrAssertionControlKind, IrChandleExpr, IrConst, IrExpr, IrExprKind,
            IrMailboxTarget, IrMailboxValue, IrProcessControl, IrProcessExpr, IrSeverityLevel,
            IrSeverityOrigin,
        };

        let value = IrExpr::new(
            IrExprKind::Const(IrConst::packed(vec![1], vec![], vec![], 1, false, None).unwrap()),
            1,
            false,
            None,
        );
        let mailbox_value = IrMailboxValue::Packed {
            value: value.clone(),
            two_state: false,
        };
        let mailbox_target = IrMailboxTarget::Packed {
            addr: "target".into(),
            width: 1,
            signed: false,
            two_state: false,
        };
        let cases = vec![
            IrStmt::Finish,
            IrStmt::FinishControl {
                verbosity: 0,
                location: "test.sv:1".into(),
            },
            IrStmt::ProgramExit,
            IrStmt::Severity {
                level: IrSeverityLevel::Fatal,
                fmt: String::new(),
                args: vec![],
                scope: "top".into(),
                location: "test.sv:1".into(),
                fatal_finish_number: Some(0),
                origin: IrSeverityOrigin::Task,
                skip_finals: false,
            },
            IrStmt::Object(Box::new(IrObjectStmt::ProcessControl {
                op: IrProcessControl::Kill,
                target: IrProcessExpr::SelfHandle,
            })),
            IrStmt::DisableTarget {
                target: IrActivationTarget::new(1, 1),
            },
            IrStmt::AssertionControl {
                kind: IrAssertionControlKind::Kill,
                args: vec![],
                scopes: vec![],
            },
            IrStmt::AssertionControl {
                kind: IrAssertionControlKind::Control,
                args: vec![value.clone()],
                scopes: vec![],
            },
            IrStmt::Object(Box::new(IrObjectStmt::MailboxPut(
                0,
                IrChandleExpr::Null,
                mailbox_value.clone(),
                false,
            ))),
            IrStmt::Object(Box::new(IrObjectStmt::MailboxPutLocal(
                "mailbox".into(),
                IrChandleExpr::Null,
                mailbox_value,
                false,
            ))),
            IrStmt::Object(Box::new(IrObjectStmt::MailboxGet(
                0,
                IrChandleExpr::Null,
                mailbox_target.clone(),
                false,
            ))),
            IrStmt::Object(Box::new(IrObjectStmt::MailboxGetLocal(
                "mailbox".into(),
                IrChandleExpr::Null,
                mailbox_target,
                true,
            ))),
            IrStmt::VpiCall {
                site: 0,
                name: "$opaque".into(),
                args: vec![],
            },
            IrStmt::While {
                cond: value.clone(),
                body: vec![],
            },
            IrStmt::Repeat {
                count: value.clone(),
                body: vec![],
            },
            IrStmt::For {
                init: vec![],
                cond: value,
                incr: vec![],
                body: vec![],
            },
            IrStmt::Forever { body: vec![] },
        ];
        let ir = IrModel::new("effects".into(), 1).unwrap();
        for statement in cases {
            assert!(effects_for_statements(&ir, &[statement]).contains(&ExecutionEffect::Terminate));
        }
    }

    #[test]
    fn suspend_and_terminate_propagate_through_statement_and_expression_calls() {
        use crate::sim::ir::{IrCall, IrCallExpr, IrDepth, IrDpiImport, IrFunc};

        let mut ir = IrModel::new("calls".into(), 1).unwrap();
        ir.funcs.push(IrFunc::new(
            "callee".into(),
            Some(IrType::packed(1, false).unwrap()),
            vec![],
            vec![],
            vec![],
            vec![
                IrStmt::Delay {
                    ticks: crate::sim::ir::IrDelay::Constant(1),
                },
                IrStmt::Finish,
            ],
        ));
        let statement = IrStmt::Call(Box::new(IrCall::new(
            0,
            vec![],
            IrDepth::PROC,
            vec![],
            vec![],
        )));
        let statement_effects = effects_for_statements(&ir, &[statement]);
        assert!(statement_effects.contains(&ExecutionEffect::Suspend));
        assert!(statement_effects.contains(&ExecutionEffect::Terminate));

        let expression = IrExpr::new(
            IrExprKind::CallFn(Box::new(IrCallExpr::new(0, vec![], IrDepth::PROC, false))),
            1,
            false,
            None,
        );
        let mut expression_effects = EffectSet::default();
        collect_expression_effects(
            &ir,
            &expression,
            &mut expression_effects,
            &mut CallVisits::summarized(&EffectSummaries::new(&ir)),
        );
        let expression_effects = expression_effects.into_vec();
        assert!(expression_effects.contains(&ExecutionEffect::Suspend));
        assert!(expression_effects.contains(&ExecutionEffect::Terminate));

        let unknown = IrStmt::Call(Box::new(IrCall::new(
            usize::MAX,
            vec![],
            IrDepth::PROC,
            vec![],
            vec![],
        )));
        let unknown_effects = effects_for_statements(&ir, &[unknown]);
        assert!(unknown_effects.contains(&ExecutionEffect::Suspend));
        assert!(unknown_effects.contains(&ExecutionEffect::Terminate));

        let mut indirect = IrCall::new(0, vec![], IrDepth::PROC, vec![], vec![]);
        indirect.virtual_dispatch = true;
        let indirect_effects = effects_for_statements(&ir, &[IrStmt::Call(Box::new(indirect))]);
        assert!(indirect_effects.contains(&ExecutionEffect::Suspend));
        assert!(indirect_effects.contains(&ExecutionEffect::Terminate));

        let mut dpi = IrFunc::new("dpi".into(), None, vec![], vec![], vec![], vec![]);
        dpi.dpi = Some(IrDpiImport::new(
            "dpi".into(),
            true,
            false,
            Vec::new(),
            None,
        ));
        ir.funcs.push(dpi);
        let dpi_effects = effects_for_statements(
            &ir,
            &[IrStmt::Call(Box::new(IrCall::new(
                1,
                vec![],
                IrDepth::PROC,
                vec![],
                vec![],
            )))],
        );
        assert!(!dpi_effects.contains(&ExecutionEffect::Suspend));
        assert!(dpi_effects.contains(&ExecutionEffect::Terminate));
    }

    /// A `ref` actual whose index can select no element stops the run at the
    /// call, so a subroutine holding such a call terminates for its callers,
    /// who then leave after calling it instead of running on. A forwarded
    /// whole `ref` formal cannot stop there.
    #[test]
    fn ref_actuals_that_can_stop_the_run_terminate_their_callers() {
        use crate::sim::ir::{IrCall, IrCallArg, IrDepth, IrFunc, IrRefStop};

        let read = IrExpr::new(
            IrExprKind::Const(
                crate::sim::ir::IrConst::packed(vec![0], vec![], vec![], 1, false, None).unwrap(),
            ),
            1,
            false,
            None,
        );
        let stop = IrRefStop {
            scope: "tb".into(),
            location: "t.sv:1:1".into(),
            waited: false,
        };
        let element = IrLhs::Bit(0, Box::new(read.clone()), false);
        let forwarded = IrLhs::Ref {
            addr: "r0".into(),
            width: 1,
            signed: false,
            two_state: false,
            const_ref: false,
            bit: None,
        };
        for (lhs, stop_unselected, stops) in [
            (element.clone(), None, false),
            (element, Some(stop.clone()), true),
            (forwarded, Some(stop), false),
        ] {
            let actual = IrCallArg::RefAddr {
                addr: "reference".into(),
                width: 1,
                signed: false,
                two_state: false,
                const_ref: false,
                lhs: Box::new(lhs),
                read: Box::new(read.clone()),
                stop_unselected,
            };
            let mut ir = IrModel::new("stops".into(), 1).unwrap();
            ir.funcs.push(IrFunc::new(
                "callee".into(),
                None,
                vec![],
                vec![],
                vec![],
                vec![],
            ));
            ir.funcs.push(IrFunc::new(
                "holder".into(),
                None,
                vec![],
                vec![],
                vec![],
                vec![IrStmt::Call(Box::new(IrCall::new(
                    0,
                    vec![actual],
                    IrDepth::PROC,
                    vec![],
                    vec![],
                )))],
            ));
            assert_eq!(
                EffectSummaries::new(&ir)
                    .of_running(1)
                    .contains(ExecutionEffect::Terminate),
                stops
            );
        }
    }

    #[test]
    fn resume_numbering_matches_emitted_yield_calls_in_both_optimizer_modes() {
        use crate::sim::opt::{self, OptConfig};

        let false_condition = IrExpr::new(
            IrExprKind::Const(
                crate::sim::ir::IrConst::packed(vec![0], vec![], vec![], 1, false, None).unwrap(),
            ),
            1,
            false,
            None,
        );
        let base = execution(
            IrShape::RunOnce,
            vec![
                IrStmt::Delay {
                    ticks: crate::sim::ir::IrDelay::Constant(1),
                },
                IrStmt::WaitAny {
                    sens: vec![],
                    refresh: false,
                },
                IrStmt::WaitCond {
                    cond: false_condition,
                    sens: vec![],
                    body: vec![],
                },
                IrStmt::WaitFork,
                IrStmt::StopControl {
                    verbosity: 0,
                    location: "test.sv:1".into(),
                },
            ],
        );
        let mut analyses = Vec::new();
        for config in [OptConfig::none(), OptConfig::default()] {
            let mut model = base.clone();
            opt::run(&mut model, &config).unwrap();
            let sites = model.analysis().sites(CoroutineId::Process(0)).unwrap();
            assert_eq!(
                sites
                    .values()
                    .map(SuspensionSite::resume)
                    .collect::<BTreeSet<_>>(),
                BTreeSet::from([1, 2, 3, 4, 5])
            );
            let rendered = crate::sim::emit_c::render(&model).unwrap();
            let yielding_calls = rendered.matches("LLG_CO_AWAIT(co, ch,").count();
            assert_eq!(yielding_calls, sites.len());
            analyses.push(model.analysis().clone());
        }
        assert_eq!(analyses[0], analyses[1]);
    }

    #[test]
    fn optimizer_retains_storage_used_only_by_execution_trigger() {
        use crate::sim::ir::{IrSignal, IrType};
        use crate::sim::opt::{self, OptConfig};

        let process = IrProcess::new(
            "p0".into(),
            "top.p".into(),
            IrShape::RunOnce,
            vec![],
            vec![],
        );
        let ir = IrModel::from_parts(
            "top".into(),
            1,
            IrModelParts {
                signals: vec![IrSignal::new(
                    "trigger_only".into(),
                    Some("top.trigger_only".into()),
                    IrType::packed(1, false).unwrap(),
                    None,
                )
                .unwrap()],
                processes: vec![process],
                spawns: vec!["p0".into()],
                ..IrModelParts::default()
            },
        )
        .unwrap();
        let mut model = ExecutionModel::lower(ir).unwrap();
        model.processes[0].blocks[0].terminator = ExecutionTerminator::Suspend {
            trigger: TriggerPlan::Signals(vec![IrDependency::scalar("trigger_only")]),
            resume: 0,
            region: ScheduleRegion::Active,
        };

        opt::run(&mut model, &OptConfig::default()).unwrap();

        assert!(!model.ir.signals[0].omit);
    }

    #[test]
    fn trigger_storage_accepts_bounded_array_elements_and_rejects_unknown_names() {
        use crate::sim::ir::IrArray;

        let ir = IrModel::from_parts(
            "top".into(),
            1,
            IrModelParts {
                arrays: vec![IrArray::new(
                    "memory".into(),
                    "top.memory".into(),
                    8,
                    false,
                    vec![(3, 0)],
                )
                .unwrap()],
                ..IrModelParts::default()
            },
        )
        .unwrap();

        let storage = TriggerStorage::new(&ir);
        assert!(storage.emits(&IrDependency::ArrayElement { array: 0, index: 0 }));
        assert!(!storage.emits(&IrDependency::ArrayElement { array: 0, index: 4 }));
        assert!(!storage.emits(&IrDependency::scalar("unknown")));
    }

    #[test]
    fn emitter_follows_distinct_resume_blocks() {
        use std::process::Command;
        use std::sync::atomic::{AtomicU64, Ordering};

        use crate::sim::ir::IrTimeKind;

        let mut model = execution(
            IrShape::RunOnce,
            vec![IrStmt::Delay {
                ticks: crate::sim::ir::IrDelay::Constant(3),
            }],
        );
        model.processes[0].blocks[0].terminator = ExecutionTerminator::Suspend {
            trigger: TriggerPlan::BodyControlled,
            resume: 1,
            region: ScheduleRegion::Active,
        };
        model.processes[0].blocks.push(ExecutionBlock {
            operations: vec![
                IrStmt::Display {
                    fmt: "\"resume=%0d\"".into(),
                    args: vec![(
                        IrExpr::try_new(
                            IrExprKind::SysFunc(Box::new(IrSysFunc::Time {
                                precision_fs: 1,
                                unit_fs: 1,
                                kind: IrTimeKind::Time,
                            })),
                            64,
                            false,
                            None,
                        )
                        .unwrap(),
                        false,
                    )],
                    newline: true,
                    default_radix: crate::sim::ir::IrDisplayRadix::Decimal,
                },
                IrStmt::Finish,
            ],
            terminator: ExecutionTerminator::Complete,
        });
        model.refresh_effects().unwrap();

        assert_eq!(
            model
                .analysis()
                .sites(CoroutineId::Process(0))
                .unwrap()
                .len(),
            1,
            "a body-controlled terminator resumes an operation-owned site"
        );

        let c = crate::sim::emit_c::render(&model).unwrap();
        let entry = c.find("_llg_exec_0_b0: ;").unwrap();
        let wait = c
            .find("llg_arm_time(LLG_CO_OWNER(ch, llg_proc_t), 3ULL)")
            .unwrap();
        let resume = wait + c[wait..].find("goto _llg_exec_0_b1;").unwrap();
        let resumed_block = c.find("_llg_exec_0_b1: ;").unwrap();
        let finish = c.find("llg_rt_finish();").unwrap();
        assert!(entry < wait && wait < resume && resume < resumed_block && resumed_block < finish);

        if !crate::sim::build::cmake_available() {
            eprintln!("SKIP execution build: cmake not available");
            return;
        }
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "llg-execution-resume-{}-{unique}",
            std::process::id()
        ));
        let result = (|| {
            let executable = crate::sim::build::build_model_cmake(&dir, &[("model.c", c.as_str())])
                .map_err(|error| error.to_string())?;
            let output = Command::new(&executable)
                .current_dir(&dir)
                .output()
                .map(crate::sim::build::model_output_to_lf)
                .map_err(|error| format!("run {}: {error}", executable.display()))?;
            if !output.status.success() {
                return Err(format!(
                    "generated execution model failed: {}",
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
            let stdout = String::from_utf8_lossy(&output.stdout);
            if stdout != "resume=3\n" {
                return Err(format!("unexpected generated execution output: {stdout:?}"));
            }
            Ok::<_, String>(())
        })();
        let _ = std::fs::remove_dir_all(&dir);
        result.unwrap();
    }

    #[test]
    fn body_controlled_terminator_requires_a_waiting_operation() {
        let mut model = execution(IrShape::RunOnce, vec![IrStmt::Nop]);
        model.processes[0].blocks[0].terminator = ExecutionTerminator::Suspend {
            trigger: TriggerPlan::BodyControlled,
            resume: 0,
            region: ScheduleRegion::Active,
        };
        model.processes[0].effects = effects_for_blocks(
            &model.ir,
            &EffectSummaries::new(&model.ir),
            &model.processes[0].blocks,
        );

        assert!(model
            .validate()
            .unwrap_err()
            .to_string()
            .contains("body-controlled"));
    }

    #[test]
    fn signal_suspension_carries_a_distinct_resume_region() {
        let mut model = execution(
            IrShape::SensLoop {
                reads: vec![IrDependency::scalar("a")],
            },
            vec![IrStmt::Nop],
        );
        model.processes[0].blocks[0].terminator = ExecutionTerminator::Suspend {
            trigger: TriggerPlan::Signals(vec![IrDependency::scalar("a")]),
            resume: 0,
            region: ScheduleRegion::Reactive,
        };
        model.refresh_effects().unwrap();

        let rendered = crate::sim::emit_c::render(&model).unwrap();
        assert!(rendered.contains("llg_wait_resume_in_region(LLG_REGION_REACTIVE);"));
    }

    #[test]
    fn optimization_rebuilds_owned_blocks_without_changing_schedule() {
        use crate::sim::opt::{self, OptConfig};

        let false_condition = crate::sim::ir::IrExpr::try_new(
            crate::sim::ir::IrExprKind::Const(
                crate::sim::ir::IrConst::packed(vec![0], vec![], vec![], 1, false, None).unwrap(),
            ),
            1,
            false,
            None,
        )
        .unwrap();
        let mut model = execution(
            IrShape::SensLoop {
                reads: vec![IrDependency::scalar("a")],
            },
            vec![IrStmt::If {
                cond: false_condition,
                then_: vec![IrStmt::Nop],
                els: None,
                check: crate::sim::ir::IrUniquePriorityCheck::None,
            }],
        );
        model.processes[0].blocks[0].terminator = ExecutionTerminator::Suspend {
            trigger: TriggerPlan::Signals(vec![IrDependency::scalar("a")]),
            resume: 1,
            region: ScheduleRegion::Active,
        };
        model.processes[0].blocks.push(ExecutionBlock {
            operations: vec![IrStmt::Finish],
            terminator: ExecutionTerminator::Suspend {
                trigger: TriggerPlan::Signals(vec![IrDependency::scalar("a")]),
                resume: 1,
                region: ScheduleRegion::Active,
            },
        });
        let terminators = model.processes()[0]
            .blocks
            .iter()
            .map(|block| block.terminator.clone())
            .collect::<Vec<_>>();

        opt::run(&mut model, &OptConfig::default()).unwrap();

        let process = &model.processes()[0];
        assert!(process.blocks[0].operations.is_empty());
        assert_eq!(process.blocks[1].operations, vec![IrStmt::Finish]);
        assert_eq!(
            process
                .blocks
                .iter()
                .map(|block| block.terminator.clone())
                .collect::<Vec<_>>(),
            terminators
        );
        assert_eq!(
            process.effects,
            vec![
                ExecutionEffect::Suspend,
                ExecutionEffect::Terminate,
                ExecutionEffect::RuntimeService,
            ]
        );
    }

    #[test]
    fn validation_rejects_a_stale_effect_summary() {
        let mut model = execution(IrShape::RunOnce, vec![IrStmt::Finish]);
        model.processes[0].effects.clear();

        assert!(model
            .validate()
            .unwrap_err()
            .to_string()
            .contains("effect summary"));
    }
}
