//! Copy forwarding (decision T1-D20).
//!
//! A copy is a zero-delay continuous assignment of a module instance whose value is a read of
//! another storage, a constant select of one or a constant cell of an array, converted to its
//! target's type (`assign w = q;`, `assign w = v[7:4];`, `assign w = mem[3];`), and whose target
//! is a whole variable, plain net or net-array cell that nothing else writes. A continuous
//! assignment updates its target whenever its source changes (IEEE 1800-2009 10.3.2), so where
//! only processes of the copy's own instance read the target, each reads the copy's value
//! expression in its place and waits on what the copy waited on, and the copy has no process and
//! no storage. Chains collapse to one read of the first storage that is no forwarded copy. A
//! reader then sees the source's value from time zero on, where it could have seen the target's
//! start value before the copy first ran: an order the scheduling semantics allow (4.7).
//!
//! A copy keeps its target ([`CopyOutcome`]) in a model with the VPI catalog or waveform
//! support, and when
//! - a hierarchical name, an assertion, a sampled-value function or a clocking block names the
//!   target, or anything but a process of the copy's instance reads it (a subroutine,
//!   `$monitor`, `$strobe`, a port link, another instance or the runtime);
//! - a force, an initializer or another process writes it;
//! - a process waits on it in its body, names it otherwise than by a value read of all of it or
//!   in its sensitivity list, or has it in its sensitivity list without re-evaluating as a
//!   continuous assignment does;
//! - a reader stores into what the copy reads in the end with a blocking store, code outside
//!   every process stores into that, or the copies form a cycle;
//! - it is a cell of a net array that the design names otherwise than by an element select with a
//!   constant index per dimension ([`CopyFacts`]), or that the model reads at another cell.
//!
//! The choice is static, per copy, and made once on the finished model.

use std::collections::{HashMap, HashSet};

use super::collection::SAMPLED_FUNCTIONS;
use super::Codegen;
use crate::core::db::{ExprKind, NodeId, NodeKind, StmtKind};
use crate::sim::ir::{
    constant_cell, IrContinuousDriver, IrDependency, IrElemSel, IrExpr, IrExprKind, IrLhs, IrModel,
    IrProcess, IrProcessKind, IrShape, IrSignal, IrStmt,
};
use crate::sim::opt::{
    folded, walk_expr_mut, walk_stmts_mut, walk_storage_references, SignalNames, StorageRefs,
};

/// Whether a copy is forwarded, or why it is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::sim) enum CopyOutcome {
    Forwarded,
    /// The model has the VPI catalog or waveform support.
    ModelObserved,
    /// The target is a net, alias, storage of no plain packed value or a cell of a net array
    /// that is read otherwise than at constant cells.
    TargetStorage,
    /// Another process, an initializer or a force writes the target.
    Writers,
    /// A hierarchical name, an assertion, a sampled-value function or a clocking block names
    /// the target, something outside every process reads it, or a redrive names it.
    Observed,
    /// A process of another instance, or a port link, reads the target.
    OtherInstance,
    /// The target is in the sensitivity list of a process that is no continuous assignment,
    /// gate, `always_comb` or `always_latch`, or of one with a delay: each of its evaluations
    /// may be seen, and the source's changes would wake it where the target's would not.
    Reader,
    /// A process waits on the target in its body, or names it otherwise than by a value read
    /// of its type or its sensitivity list.
    Waited,
    /// A reader stores into what the copy reads.
    Loop,
}

/// Forward the copies of `model` whose targets nothing observes (module docs), on the finished
/// model before execution lowering, by what `facts` says of its storage. Returns what it
/// decided for each copy, in process order.
pub(in crate::sim) fn forward_copies(model: &mut IrModel, facts: &CopyFacts) -> Vec<CopyOutcome> {
    let mut copies = find_copies(model);
    if copies.is_empty() {
        return Vec::new();
    }
    if model.vpi_catalog || model.waveform {
        return vec![CopyOutcome::ModelObserved; copies.len()];
    }
    let mut refs = References::of(model, Cells::of(model, &facts.constant_cells));
    for (signal, _) in facts
        .observed
        .iter()
        .enumerate()
        .filter(|(_, named)| **named)
    {
        if let Some(&storage) = refs.storage.get(signal) {
            refs.observed[storage as usize] = true;
        }
    }
    for copy in &mut copies {
        copy.source = refs.source(&copy.value);
    }
    let redriven = redriven_storage(model, &refs);
    let cell_stored = model.cell_stored_signals();
    let mut outcomes = copies
        .iter()
        .map(|copy| classify(model, &refs, &redriven, &cell_stored, copy))
        .collect::<Vec<_>>();
    // Resolve the chains of the copies forwarded so far. A copy that is part of a cycle keeps
    // its target, and so does one whose reader stores into what the copy reads in the end with
    // a blocking store, or whose sources code outside every process stores: such a reader can
    // read the target in the activation that stored its source, before the copy ran. Keeping a
    // target changes what the copies reading it resolve to.
    let (by_storage, resolved) = loop {
        let by_storage = copies
            .iter()
            .enumerate()
            .filter(|(at, _)| outcomes[*at] == CopyOutcome::Forwarded)
            .map(|(at, copy)| (copy.storage, at))
            .collect::<HashMap<_, _>>();
        let resolved = resolve_chains(&copies, &by_storage);
        let mut changed = false;
        for (&storage, &at) in &by_storage {
            let looped = resolved[at].as_ref().is_none_or(|resolved| {
                resolved
                    .sources
                    .iter()
                    .any(|source| refs.stored_outside[*source as usize])
                    || refs.readers(storage).iter().any(|(_, reader, _)| {
                        refs.blocking_stores(*reader)
                            .iter()
                            .any(|(_, stored)| resolved.sources.contains(stored))
                    })
            });
            if looped {
                outcomes[at] = CopyOutcome::Loop;
                changed = true;
            }
        }
        if !changed {
            break (by_storage, resolved);
        }
    };
    rewrite_readers(model, &refs, &copies, &by_storage, &resolved);
    remove_forwarded(model, &refs, &copies, &by_storage);
    outcomes
}

/// Why `copy` keeps its target apart from loops, or `Forwarded`.
fn classify(
    model: &IrModel,
    refs: &References,
    redriven: &HashSet<u32>,
    cell_stored: &[bool],
    copy: &Copy,
) -> CopyOutcome {
    let process = &model.processes[copy.process];
    let storage = copy.storage as usize;
    let signal = &model.signals[storage];
    let IrShape::SensLoop { .. } = process.shape else {
        return CopyOutcome::TargetStorage;
    };
    if !matches!(signal.ty, crate::sim::ir::IrType::Packed { .. })
        || signal.net_driver.is_some()
        || !signal.net_alias.is_empty()
        || signal.alias.is_some()
        || signal.omit
        || (cell_stored[storage]
            && refs
                .cells
                .array_of(storage)
                .is_none_or(|array| refs.opaque[array as usize]))
    {
        return CopyOutcome::TargetStorage;
    }
    if refs.writers[storage] != Who::Process(copy.process as u32) {
        return CopyOutcome::Writers;
    }
    if refs.observed[storage] || redriven.contains(&copy.storage) {
        return CopyOutcome::Observed;
    }
    for &(_, reader, role) in refs.readers(copy.storage) {
        let other = &model.processes[reader as usize];
        if reader as usize == copy.process {
            return CopyOutcome::Loop;
        }
        if other.port_link() || other.instance != process.instance {
            return CopyOutcome::OtherInstance;
        }
        if role == Role::Sensitivity && (!reevaluates(other) || refs.delayed[reader as usize]) {
            return CopyOutcome::Reader;
        }
        if role == Role::Other {
            return CopyOutcome::Waited;
        }
    }
    CopyOutcome::Forwarded
}

/// Whether every evaluation of `process` computes what it stores from what it reads and nothing
/// else sees it: a continuous assignment, a gate, `always_comb` or `always_latch` (9.2.2.2
/// forbids their blocking timing controls).
fn reevaluates(process: &IrProcess) -> bool {
    match process.kind() {
        IrProcessKind::Synthetic => matches!(
            process.continuous,
            Some(IrContinuousDriver::Assignment | IrContinuousDriver::Primitive)
        ),
        IrProcessKind::Comb | IrProcessKind::Latch => true,
        IrProcessKind::Always
        | IrProcessKind::FlipFlop
        | IrProcessKind::Initial
        | IrProcessKind::Final => false,
    }
}

/// The storage a redrive row names: what a release writes and what its action reads, which a
/// forwarded copy would no longer hold.
fn redriven_storage(model: &mut IrModel, refs: &References) -> HashSet<u32> {
    let mut found = HashSet::new();
    let mut redrives = std::mem::take(&mut model.redrives);
    for redrive in &mut redrives {
        for target in &redrive.targets {
            if let crate::sim::ir::IrRedriveTarget::Signal(signal) = target {
                found.extend(refs.storage.get(*signal).copied());
            }
        }
        match &mut redrive.action {
            crate::sim::ir::IrRedriveAction::Copy(signal) => {
                found.extend(refs.storage.get(*signal).copied())
            }
            crate::sim::ir::IrRedriveAction::Evaluate(body) => {
                walk_stmts_mut(body, &mut |expression| {
                    if let IrExprKind::SigRead(signal) = expression.kind {
                        found.extend(refs.storage.get(signal).copied());
                    }
                });
            }
            crate::sim::ir::IrRedriveAction::Constant(_)
            | crate::sim::ir::IrRedriveAction::ConstantBits { .. }
            | crate::sim::ir::IrRedriveAction::Committed => {}
        }
    }
    model.redrives = redrives;
    found
}

/// A forwarded copy's value, dependencies and the storages it reads once every forwarded copy
/// it reads is resolved.
struct Resolved {
    value: IrExpr,
    dependencies: Vec<IrDependency>,
    sources: Vec<u32>,
}

/// The resolution of each copy in `by_storage` (by position in `copies`); `None` for a copy of
/// a cycle of copies and for every copy that is not forwarded.
fn resolve_chains(copies: &[Copy], by_storage: &HashMap<u32, usize>) -> Vec<Option<Resolved>> {
    const UNSEEN: u8 = 0;
    const OPEN: u8 = 1;
    const DONE: u8 = 2;
    let mut state = vec![UNSEEN; copies.len()];
    let mut resolved: Vec<Option<Resolved>> = (0..copies.len()).map(|_| None).collect();
    let source = |at: usize| {
        copies[at]
            .source
            .and_then(|storage| by_storage.get(&storage))
            .copied()
    };
    for &start in by_storage.values() {
        // The chain from `start` to the first copy that is resolved or reads no forwarded copy.
        let mut chain = Vec::new();
        let mut at = start;
        let mut cycle = false;
        loop {
            if state[at] == OPEN {
                cycle = true;
                break;
            }
            if state[at] == DONE {
                break;
            }
            state[at] = OPEN;
            chain.push(at);
            match source(at) {
                Some(next) => at = next,
                None => break,
            }
        }
        for &at in chain.iter().rev() {
            state[at] = DONE;
            if cycle {
                continue;
            }
            let through = source(at).and_then(|next| resolved[next].as_ref());
            if source(at).is_some() && through.is_none() {
                continue;
            }
            resolved[at] = Some(resolve_one(&copies[at], through));
        }
    }
    resolved
}

/// The resolution of `copy`, whose source is the forwarded copy resolved as `through`, if any.
fn resolve_one(copy: &Copy, through: Option<&Resolved>) -> Resolved {
    let Some(through) = through else {
        return Resolved {
            value: copy.value.clone(),
            dependencies: copy.reads.clone(),
            sources: copy.source.into_iter().collect(),
        };
    };
    // A storage select holds one read: the source's, of all of the source (a part of a cell
    // makes the cell's copy `Waited`).
    let mut value = copy.value.clone();
    walk_expr_mut(&mut value, &mut |expression| {
        if matches!(
            expression.kind,
            IrExprKind::SigRead(_)
                | IrExprKind::ArrayRead {
                    elem_sel: IrElemSel::Whole,
                    ..
                }
        ) {
            *expression = through.value.clone();
        }
    });
    Resolved {
        value,
        dependencies: through.dependencies.clone(),
        sources: through.sources.clone(),
    }
}

/// The read a storage select makes: its signal or array read.
fn source_read(value: &IrExpr) -> &IrExpr {
    match &value.kind {
        IrExprKind::Convert { a }
        | IrExprKind::Resize { a }
        | IrExprKind::ToTwoState { a }
        | IrExprKind::PartSel { base: a, .. }
        | IrExprKind::BitSel { base: a, .. }
        | IrExprKind::IdxPartSel { base: a, .. } => source_read(a),
        _ => value,
    }
}

/// Make every process read the resolved values of the forwarded copies in `by_storage` and
/// wait where they waited.
fn rewrite_readers(
    model: &mut IrModel,
    refs: &References,
    copies: &[Copy],
    by_storage: &HashMap<u32, usize>,
    resolved: &[Option<Resolved>],
) {
    if by_storage.is_empty() {
        return;
    }
    let forwarded_storage = |storage: u32| {
        by_storage
            .get(&storage)
            .and_then(|&at| resolved[at].as_ref())
    };
    let forwarded = |signal: usize| {
        refs.storage
            .get(signal)
            .and_then(|storage| forwarded_storage(*storage))
    };
    let removed = by_storage
        .values()
        .map(|&at| copies[at].process)
        .collect::<HashSet<_>>();
    // Only the processes `refs` saw reading a forwarded target need a rewrite.
    let mut readers = HashSet::new();
    for storage in by_storage.keys() {
        readers.extend(
            refs.readers(*storage)
                .iter()
                .map(|(_, reader, _)| *reader as usize)
                .filter(|reader| !removed.contains(reader)),
        );
    }
    let signals = &model.signals;
    // A bit range of a forwarded target maps to all of its source's dependencies.
    let dependency_target = |dependency: &IrDependency| match whole_dependency(dependency) {
        IrDependency::ArrayElement { array, index } => {
            refs.cells.signal(*array, *index).and_then(forwarded)
        }
        _ => refs
            .names
            .dependency(dependency, signals)
            .and_then(forwarded),
    };
    let remap = |dependencies: &mut Vec<IrDependency>| {
        if !dependencies
            .iter()
            .any(|dependency| dependency_target(dependency).is_some())
        {
            return;
        }
        let mut mapped = Vec::with_capacity(dependencies.len());
        for dependency in dependencies.drain(..) {
            match dependency_target(&dependency) {
                Some(resolved) => mapped.extend(resolved.dependencies.iter().cloned()),
                None => mapped.push(dependency),
            }
        }
        let mut seen = HashSet::with_capacity(mapped.len());
        mapped.retain(|dependency| seen.insert(dependency.clone()));
        *dependencies = mapped;
    };
    for reader in readers {
        let process = &mut model.processes[reader];
        walk_stmts_mut(&mut process.body, &mut |expression| {
            let read = match &expression.kind {
                IrExprKind::SigRead(signal) => forwarded(*signal),
                IrExprKind::ArrayRead {
                    arr,
                    indices,
                    elem_sel: IrElemSel::Whole,
                } => match refs.cells.read(*arr, indices) {
                    CellRead::Cell(signal) => forwarded(signal),
                    CellRead::None | CellRead::Opaque => None,
                },
                _ => None,
            };
            if let Some(resolved) = read {
                *expression = resolved.value.clone();
            }
        });
        if let IrShape::SensLoop { reads } = &mut process.shape {
            remap(reads);
        }
        if let Some(reads) = &mut process.member_reads {
            remap(reads);
        }
    }
}

/// The storage `dependency` names, inside any bit range of it.
fn whole_dependency(dependency: &IrDependency) -> &IrDependency {
    let mut whole = dependency;
    while let IrDependency::PackedRange { storage, .. } = whole {
        whole = storage;
    }
    whole
}

/// Drop the processes of the forwarded copies in `by_storage` and the storage of their targets,
/// with every signal that names it.
fn remove_forwarded(
    model: &mut IrModel,
    refs: &References,
    copies: &[Copy],
    by_storage: &HashMap<u32, usize>,
) {
    if by_storage.is_empty() {
        return;
    }
    let removed = by_storage
        .values()
        .map(|&at| copies[at].process)
        .collect::<HashSet<_>>();
    let names = removed
        .iter()
        .map(|&process| model.processes[process].c_name.clone())
        .collect::<HashSet<_>>();
    let processes = std::mem::take(&mut model.processes);
    model.processes = processes
        .into_iter()
        .enumerate()
        .filter(|(index, _)| !removed.contains(index))
        .map(|(_, process)| process)
        .collect();
    model.spawns.retain(|name| !names.contains(name));
    for (signal, storage) in model.signals.iter_mut().zip(&refs.storage) {
        if by_storage.contains_key(storage) {
            signal.omit = true;
        }
    }
}

/// One copy: its process, target storage, value as the target holds it and the storage the
/// value reads, when that is a signal or a cell of `Cells`.
struct Copy {
    process: usize,
    storage: u32,
    value: IrExpr,
    /// The sensitivity list the copy's process waits on.
    reads: Vec<IrDependency>,
    source: Option<u32>,
}

/// Every continuous assignment of `model` that is a copy by its shape alone: one undelayed
/// blocking assignment of a whole packed signal from a storage select, in a process of a
/// module instance that starts at time zero and waits on its sensitivity list.
fn find_copies(model: &IrModel) -> Vec<Copy> {
    let names = SignalNames::new(&model.signals);
    let spawned = model
        .spawns
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    let mut copies = Vec::new();
    for (index, process) in model.processes.iter().enumerate() {
        if process.continuous != Some(IrContinuousDriver::Assignment)
            || process.instance.is_none()
            || process.program.is_some()
            || process.checker
            || !process.pre_fns.is_empty()
            || !spawned.contains(process.c_name.as_str())
        {
            continue;
        }
        let IrShape::SensLoop { reads } = &process.shape else {
            continue;
        };
        if reads.is_empty() {
            continue;
        }
        let [statement] = process.body.as_slice() else {
            continue;
        };
        let IrStmt::Assign {
            lhs: IrLhs::Whole(target),
            rhs,
            nba: false,
        } = statement.unlocated()
        else {
            continue;
        };
        let Some(signal) = model.signals.get(*target) else {
            continue;
        };
        if signal.ty.width() == 0 || rhs.fill.is_some() || !storage_select(model, rhs) {
            continue;
        }
        let first = names.get(&signal.c_name).unwrap_or(*target);
        copies.push(Copy {
            process: index,
            storage: model.signals[first].alias.unwrap_or(first) as u32,
            value: rhs.clone().stored_as(&signal.ty),
            reads: reads.clone(),
            source: None,
        });
    }
    copies
}

/// Whether `value` reads one storage through constant selects and conversions only.
fn storage_select(model: &IrModel, value: &IrExpr) -> bool {
    let constant = constant_expression;
    match &value.kind {
        IrExprKind::SigRead(_) => value.fill.is_none(),
        IrExprKind::Convert { a } | IrExprKind::Resize { a } | IrExprKind::ToTwoState { a } => {
            storage_select(model, a)
        }
        IrExprKind::PartSel { base, .. } => storage_select(model, base),
        IrExprKind::BitSel { base, idx } => constant(idx) && storage_select(model, base),
        IrExprKind::IdxPartSel {
            base,
            base_idx,
            width_expr,
            ..
        } => constant(base_idx) && constant(width_expr) && storage_select(model, base),
        IrExprKind::ArrayRead {
            arr,
            indices,
            elem_sel,
        } => {
            matches!(elem_sel, IrElemSel::Whole | IrElemSel::Part(..))
                && indices.iter().all(constant_expression)
                && model
                    .arrays
                    .get(*arr)
                    .is_some_and(|array| !array.real && indices.len() == array.dims.len())
        }
        _ => false,
    }
}

/// Whether `expression` computes a constant: operators over literals, without a read.
fn constant_expression(expression: &IrExpr) -> bool {
    match &expression.kind {
        IrExprKind::Const(constant) => constant.real.is_none(),
        IrExprKind::Bin { a, b, .. } => constant_expression(a) && constant_expression(b),
        IrExprKind::Un { a, .. }
        | IrExprKind::Resize { a }
        | IrExprKind::Convert { a }
        | IrExprKind::ToTwoState { a } => constant_expression(a),
        _ => false,
    }
}

/// How a process names a storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    /// A value read of all of the storage in its body.
    Value,
    /// A dependency of its sensitivity list.
    Sensitivity,
    /// Anything else: a wait, a dependency or an address in its body, or a read of part of a
    /// cell.
    Other,
}

/// Who writes a storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    Nobody,
    Process(u32),
    Many,
}

/// The storage-walk recorder: how each process names each storage, who writes it and whether
/// anything outside every process reads it.
struct References {
    names: SignalNames,
    /// By signal: the first signal of its C name.
    storage: Vec<u32>,
    current: Option<u32>,
    sensitivity: bool,
    /// The signal the dependency being walked names, read next.
    pending: Option<usize>,
    /// (storage, process, role) of every reference in a process, sorted and unique once built.
    reads: Vec<(u32, u32, Role)>,
    read_starts: Vec<u32>,
    /// (process, storage) of every blocking store of a process, sorted and unique once built.
    blocking: Vec<(u32, u32)>,
    blocking_starts: Vec<u32>,
    /// Whether the statement being walked is a nonblocking assignment.
    nonblocking: bool,
    /// By process: a statement of its body has a delay.
    delayed: Vec<bool>,
    writers: Vec<Who>,
    /// By signal: code outside every process (a subroutine, initializer or force) stores it.
    stored_outside: Vec<bool>,
    observed: Vec<bool>,
    /// By signal: the width and sign of a read of all of it, which an element read of a cell
    /// must have to read the cell's value.
    types: Vec<(u32, bool)>,
    cells: Cells,
    /// By array: a cell of `cells` is read at an index that selects no stored cell, or the
    /// whole array is read.
    opaque: Vec<bool>,
}

impl References {
    fn of(model: &IrModel, cells: Cells) -> Self {
        let names = SignalNames::new(&model.signals);
        let storage = model
            .signals
            .iter()
            .enumerate()
            .map(|(index, signal)| {
                let first = names.get(&signal.c_name).unwrap_or(index);
                model.signals[first].alias.unwrap_or(first) as u32
            })
            .collect();
        let refs = Self {
            names,
            storage,
            current: None,
            sensitivity: false,
            pending: None,
            reads: Vec::new(),
            read_starts: Vec::new(),
            blocking: Vec::new(),
            blocking_starts: Vec::new(),
            nonblocking: false,
            delayed: vec![false; model.processes.len()],
            writers: vec![Who::Nobody; model.signals.len()],
            stored_outside: vec![false; model.signals.len()],
            observed: vec![false; model.signals.len()],
            types: model
                .signals
                .iter()
                .map(|signal| (signal.ty.width(), signal.ty.signed()))
                .collect(),
            cells,
            opaque: vec![false; model.arrays.len()],
        };
        let mut recorder = Recorder {
            refs,
            signals: &model.signals,
        };
        walk_storage_references(model, None, &mut recorder);
        let mut refs = recorder.refs;
        refs.reads.sort_unstable();
        refs.reads.dedup();
        refs.read_starts = starts(
            refs.reads.iter().map(|(storage, ..)| *storage),
            model.signals.len(),
        );
        refs.blocking.sort_unstable();
        refs.blocking.dedup();
        refs.blocking_starts = starts(
            refs.blocking.iter().map(|(process, _)| *process),
            model.processes.len(),
        );
        refs
    }

    /// The (process, role) references of `storage` by processes.
    fn readers(&self, storage: u32) -> &[(u32, u32, Role)] {
        let range = self.read_starts[storage as usize] as usize
            ..self.read_starts[storage as usize + 1] as usize;
        &self.reads[range]
    }

    /// The storages process `process` stores into with a blocking store.
    fn blocking_stores(&self, process: u32) -> &[(u32, u32)] {
        let range = self.blocking_starts[process as usize] as usize
            ..self.blocking_starts[process as usize + 1] as usize;
        &self.blocking[range]
    }

    /// The storage the storage select `value` reads, when it is a signal or a cell of `cells`.
    fn source(&self, value: &IrExpr) -> Option<u32> {
        match &source_read(value).kind {
            IrExprKind::SigRead(signal) => self.storage.get(*signal).copied(),
            IrExprKind::ArrayRead { arr, indices, .. } => match self.cells.read(*arr, indices) {
                CellRead::Cell(signal) => self.storage.get(signal).copied(),
                CellRead::None | CellRead::Opaque => None,
            },
            _ => None,
        }
    }

    fn note(&mut self, signal: usize, role: Role) {
        let Some(&storage) = self.storage.get(signal) else {
            return;
        };
        match self.current {
            Some(process) => self.reads.push((storage, process, role)),
            None => self.observed[storage as usize] = true,
        }
    }
}

/// Records [`References`] in a walk of the model whose signals are `signals`.
struct Recorder<'m> {
    refs: References,
    signals: &'m [IrSignal],
}

impl StorageRefs for Recorder<'_> {
    fn names(&self) -> &SignalNames {
        &self.refs.names
    }

    fn read(&mut self, signal: usize) {
        let role = if self.refs.pending.take() == Some(signal) && self.refs.sensitivity {
            Role::Sensitivity
        } else {
            Role::Other
        };
        self.refs.note(signal, role);
    }

    fn value_read(&mut self, signal: usize, expression: &IrExpr) {
        self.refs.pending = None;
        // Validation gives a signal read the signal's own type.
        let role = if expression.fill.is_none() {
            Role::Value
        } else {
            Role::Other
        };
        self.refs.note(signal, role);
    }

    fn write(&mut self, signal: usize) {
        self.refs.pending = None;
        let Some(&storage) = self.refs.storage.get(signal) else {
            return;
        };
        let who = self.refs.current.map_or(Who::Many, Who::Process);
        let writer = &mut self.refs.writers[storage as usize];
        *writer = match (*writer, who) {
            (Who::Nobody, who) => who,
            (Who::Process(a), Who::Process(b)) if a == b => *writer,
            _ => Who::Many,
        };
        match self.refs.current {
            Some(process) if !self.refs.nonblocking => self.refs.blocking.push((process, storage)),
            Some(_) => {}
            None => self.refs.stored_outside[storage as usize] = true,
        }
    }

    fn address(&mut self, address: &str, write: bool) {
        self.refs.pending = None;
        if let Some(signal) = self.refs.names.get(address.trim_start_matches('&')) {
            self.refs.note(signal, Role::Other);
            if write {
                self.write(signal);
            }
        }
    }

    fn statement(&mut self, statement: &IrStmt) {
        self.refs.pending = None;
        self.refs.nonblocking = matches!(
            statement,
            IrStmt::Assign { nba: true, .. } | IrStmt::DelayedAssign { .. }
        );
        if let Some(process) = self.refs.current.filter(|_| statement.delayed()) {
            self.refs.delayed[process as usize] = true;
        }
    }

    fn body(&mut self, process: Option<usize>) {
        self.refs.pending = None;
        self.refs.sensitivity = false;
        self.refs.current = process.map(|process| process as u32);
    }

    fn sensitivity(&mut self, process: Option<usize>) {
        self.refs.pending = None;
        self.refs.sensitivity = process.is_some();
        self.refs.current = process.map(|process| process as u32);
    }

    fn initializer(&mut self, signal: usize, _before_processes: bool) {
        self.refs.pending = None;
        // Even one that runs before every process (T0-D1) gives the target a start value of its
        // own, which its readers could see before the copy first runs.
        if let Some(&storage) = self.refs.storage.get(signal) {
            self.refs.writers[storage as usize] = Who::Many;
        }
    }

    fn array_value_read(&mut self, array: usize, expression: &IrExpr) {
        self.refs.pending = None;
        let IrExprKind::ArrayRead {
            indices, elem_sel, ..
        } = &expression.kind
        else {
            return;
        };
        match self.refs.cells.read(array, indices) {
            CellRead::None => {}
            CellRead::Opaque => self.refs.opaque[array] = true,
            CellRead::Cell(signal) => {
                let whole = matches!(elem_sel, IrElemSel::Whole)
                    && expression.fill.is_none()
                    && self.refs.types.get(signal) == Some(&(expression.width, expression.signed));
                self.refs
                    .note(signal, if whole { Role::Value } else { Role::Other });
            }
        }
    }

    fn dependency(&mut self, dependency: &IrDependency) {
        self.refs.pending = None;
        match whole_dependency(dependency) {
            IrDependency::ArrayElement { array, index } if self.refs.cells.holds(*array) => {
                match self.refs.cells.signal(*array, *index) {
                    Some(signal) => {
                        let role = if self.refs.sensitivity {
                            Role::Sensitivity
                        } else {
                            Role::Other
                        };
                        self.refs.note(signal, role);
                    }
                    None => self.refs.opaque[*array] = true,
                }
            }
            IrDependency::ArrayContents(array) if self.refs.cells.holds(*array) => {
                self.refs.opaque[*array] = true;
            }
            _ => {
                self.refs.pending = self.refs.names.dependency(dependency, self.signals);
            }
        }
    }
}

/// The stored cells (`IrNetArray::stored`) of the net arrays the design names only through
/// constant element selects.
struct Cells {
    /// By array: its dimensions, when it is such an array.
    dims: Vec<Option<Vec<(i32, i32)>>>,
    /// The signal of each stored cell, by (array, cell).
    signals: HashMap<(usize, u64), usize>,
    /// The array of each such cell, by signal.
    arrays: HashMap<usize, u32>,
}

/// What an element read of an array reads, as far as `Cells` is concerned.
enum CellRead {
    /// An array of no stored cell `Cells` holds.
    None,
    /// The stored cell of this signal.
    Cell(usize),
    /// An index that selects no stored cell, or none known before the model runs.
    Opaque,
}

impl Cells {
    fn of(model: &IrModel, constant_cells: &[bool]) -> Self {
        let mut cells = Self {
            dims: vec![None; model.arrays.len()],
            signals: HashMap::new(),
            arrays: HashMap::new(),
        };
        for (index, array) in model.arrays.iter().enumerate() {
            let Some(net) = array.net.as_ref() else {
                continue;
            };
            if !constant_cells.get(index).copied().unwrap_or(false) || net.stored.is_empty() {
                continue;
            }
            cells.dims[index] = Some(array.dims.clone());
            for &(element, signal) in &net.stored {
                cells.signals.insert((index, element), signal);
                cells.arrays.insert(signal, index as u32);
            }
        }
        cells
    }

    fn holds(&self, array: usize) -> bool {
        self.dims.get(array).is_some_and(Option::is_some)
    }

    /// The signal of stored cell `cell` of `array`.
    fn signal(&self, array: usize, cell: u64) -> Option<usize> {
        self.signals.get(&(array, cell)).copied()
    }

    /// The array whose stored cell `signal` is.
    fn array_of(&self, signal: usize) -> Option<u32> {
        self.arrays.get(&signal).copied()
    }

    /// What an element read of `array` at `indices` reads.
    fn read(&self, array: usize, indices: &[IrExpr]) -> CellRead {
        let Some(Some(dims)) = self.dims.get(array) else {
            return CellRead::None;
        };
        let indices = indices.iter().map(folded).collect::<Vec<_>>();
        constant_cell(dims, &indices)
            .and_then(|cell| self.signal(array, cell))
            .map_or(CellRead::Opaque, CellRead::Cell)
    }
}

/// What the design says about the storage of `model` (module docs).
pub(super) struct CopyFacts {
    /// By model array: a net array of a module instance that the design names only through
    /// element selects with a constant index per dimension, so that every read of it in the
    /// model reads a cell at a constant index. Interface arrays, which virtual interfaces reach
    /// at run time, are none.
    constant_cells: Vec<bool>,
    /// By model signal: a hierarchical name, an assertion, a sampled-value function or a
    /// clocking block names it.
    observed: Vec<bool>,
}

impl Codegen<'_> {
    /// The [`CopyFacts`] of `model`, the model this generator lowered.
    pub(super) fn copy_facts(&self, model: &IrModel) -> CopyFacts {
        let mut candidates = HashMap::new();
        for (node, info) in self.array_globals.unordered() {
            let interface = self.owning_inst(*node).is_some_and(|instance| {
                matches!(
                    self.kind(instance),
                    NodeKind::ModuleInst {
                        is_interface: true,
                        ..
                    }
                )
            });
            if info.is_net && !info.real && !interface {
                candidates.insert(*node, (info.ir, info.dims.len()));
            }
        }
        let mut facts = CopyFacts {
            constant_cells: vec![false; model.arrays.len()],
            observed: vec![false; model.signals.len()],
        };
        for (ir, _) in candidates.values() {
            if let Some(entry) = facts.constant_cells.get_mut(*ir) {
                *entry = true;
            }
        }
        // Clocking blocks sample their signals (14.13) at their events.
        let clocking = self
            .db
            .clocking_vars()
            .values()
            .map(|var| var.expression)
            .chain(self.db.clocking_blocks().values().map(|block| block.event))
            .collect::<HashSet<_>>();
        let mut sampled = vec![None; self.db.node_count()];
        let mut references = Vec::new();
        for id in self.db.node_ids() {
            let kind = self.kind(id);
            references.clear();
            kind.append_references(&mut references);
            let observed = match kind {
                NodeKind::Expr(ExprKind::HierPath { .. }) => true,
                NodeKind::Expr(ExprKind::Ref { .. }) => {
                    self.db.semantic_detail(id) == Some("HierarchicalValue")
                        || self.sampled(id, &clocking, &mut sampled)
                }
                _ => false,
            };
            for target in &references {
                if observed {
                    if let Some(entry) = self
                        .sig_globals
                        .get(target)
                        .and_then(|info| facts.observed.get_mut(info.ir))
                    {
                        *entry = true;
                    }
                }
                let Some(&(ir, dimensions)) = candidates.get(target) else {
                    continue;
                };
                if observed || !self.constant_cell_reference(id, *target, dimensions) {
                    if let Some(entry) = facts.constant_cells.get_mut(ir) {
                        *entry = false;
                    }
                }
            }
        }
        facts
    }

    /// Whether node `id` is part of an assertion, a sampled-value function call or one of the
    /// `clocking` expressions, by `known` (by node index, what earlier calls found).
    fn sampled(&self, id: NodeId, clocking: &HashSet<NodeId>, known: &mut [Option<bool>]) -> bool {
        let mut chain = Vec::new();
        let mut at = Some(id);
        let found = loop {
            let Some(node) = at else {
                break false;
            };
            if let Some(found) = known[node.index()] {
                break found;
            }
            let root = match self.kind(node) {
                NodeKind::AssertionExpr(_)
                | NodeKind::Stmt(
                    StmtKind::ConcurrentAssertion { .. } | StmtKind::ImmediateAssertion { .. },
                ) => true,
                NodeKind::SysCall { name } => SAMPLED_FUNCTIONS.contains(&name.as_str()),
                _ => clocking.contains(&node),
            };
            chain.push(node);
            if root {
                break true;
            }
            at = self.node(node).parent;
        };
        for node in chain {
            known[node.index()] = Some(found);
        }
        found
    }

    /// Whether node `id`, which names `array`, is an element select of it with `dimensions`
    /// constant indices, or the simple name of the array such a select holds.
    fn constant_cell_reference(&self, id: NodeId, array: NodeId, dimensions: usize) -> bool {
        let select = |node: NodeId| match self.kind(node) {
            NodeKind::Expr(ExprKind::ArraySelect { base, indices }) => {
                *base == array
                    && indices.len() == dimensions
                    && indices
                        .iter()
                        .all(|index| self.eval_bound_i128(*index).is_ok())
            }
            _ => false,
        };
        match self.kind(id) {
            NodeKind::Expr(ExprKind::ArraySelect { .. }) => select(id),
            NodeKind::Expr(ExprKind::Ref { .. }) => self.node(id).parent.is_some_and(select),
            _ => false,
        }
    }
}

/// CSR starts of `keys`, sorted, over `0..count`.
fn starts(keys: impl Iterator<Item = u32>, count: usize) -> Vec<u32> {
    let mut starts = vec![0u32; count + 1];
    for key in keys {
        starts[key as usize + 1] += 1;
    }
    for at in 0..count {
        starts[at + 1] += starts[at];
    }
    starts
}

#[cfg(test)]
mod tests;
