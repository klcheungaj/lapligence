//! Combinational members absorbed into their one reader.
//!
//! A member A whose only output is read by exactly one other member B of the same module
//! instance, and by nothing else that could observe it, is absorbed into B: B's evaluation
//! computes A's expression where it read A's output. A keeps its rank and its place in its
//! rank's queue, and B reads nothing else a member stores into, so B is queued exactly where
//! A's store would have queued it (or, when A's value did not change, evaluated to no change)
//! and every evaluation and publication of the model keeps its place; once B has started,
//! taking A from its queue only marks B (`llg_comb_member_t.relay`, scheduler/combinational.c),
//! which saves A's call, store and reader walk. Until B has started, A evaluates as before, and
//! B's start still reads the output, so time zero is unchanged. A starts before B, so B's later
//! evaluations never see an output A has not yet computed.
//!
//! Static facts decide every pair; a model with the VPI catalog or waveform support has no
//! pair, since anything there may observe the output. The output keeps its storage (only A
//! writes it, until B starts), and B's extra evaluations when A's value would not have
//! changed leave B's outputs as they are.

use std::collections::HashMap;

use super::{CombinationalOrder, ExecutionProcess};
use crate::sim::ir::{IrExpr, IrExprKind, IrLhs, IrModel, IrStmt};
use crate::sim::opt::{walk_stmts_mut, walk_storage_references, SignalNames, StorageRefs};

/// The members absorbed into their reader and the evaluation each reader takes instead.
#[derive(Clone, Debug, Default)]
pub struct MemberFusion {
    /// By absorbed member (lowered process index): the member that absorbs it.
    absorbed: HashMap<usize, usize>,
    /// By absorbing member (lowered process index): its evaluation with every read of an
    /// absorbed output replaced by the absorbed member's expression.
    fused: HashMap<usize, Vec<IrStmt>>,
}

impl MemberFusion {
    /// The fusion of `processes`, the lowered processes of `ir` with their members `order`.
    pub fn of(ir: &IrModel, processes: &[ExecutionProcess], order: &CombinationalOrder) -> Self {
        analyze(ir, processes, order).0
    }

    /// The member (by index in `processes`) that absorbs `process`, if any.
    pub fn absorbed_by(&self, process: usize) -> Option<usize> {
        self.absorbed.get(&process).copied()
    }

    /// The evaluation member `process` takes once it has started, when it absorbs others.
    pub fn fused_body(&self, process: usize) -> Option<&[IrStmt]> {
        self.fused.get(&process).map(Vec::as_slice)
    }

    /// How many members are absorbed.
    pub fn absorbed(&self) -> usize {
        self.absorbed.len()
    }

    /// What the analysis of `of` finds for each member of `processes`, in process order.
    pub fn census(
        ir: &IrModel,
        processes: &[ExecutionProcess],
        order: &CombinationalOrder,
    ) -> Vec<MemberCensus> {
        analyze(ir, processes, order).1
    }
}

/// What the analysis found for one member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberCensus {
    /// The member, by index in the lowered processes.
    pub process: usize,
    /// Every output is read by members of the member's instance only, and by nothing else.
    pub internal: bool,
    /// The members reading its outputs, when `internal`.
    pub readers: Vec<usize>,
    /// Whether it is absorbed, absorbs another member, or why it is kept.
    pub outcome: Outcome,
}

/// Whether a member is absorbed, absorbs others, or neither and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Absorbed { into: usize },
    Absorbs,
    Kept(Kept),
}

/// Why a member is not absorbed, in the order the analysis tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kept {
    /// The model has the VPI catalog or waveform support.
    ModelObserved,
    /// A port connection, or a process of no module instance.
    NoInstance,
    /// The member shares a loop of the logic with another member.
    Loop,
    /// It stores into an array, or into no storage.
    NoSignalOutput,
    /// It stores into more than one storage.
    SeveralOutputs,
    /// Another process or an initializer stores into an output too.
    SharedOutput,
    /// A process that is no member, a subroutine, an assertion, a monitor or
    /// another consumer outside the members reads an output.
    Observed,
    /// An output is a net with alias views, a real or packed storage no
    /// member function owns as one value.
    OutputStorage,
    /// A member of another instance, or a port connection, reads an output.
    OtherInstance,
    /// Nothing reads its output.
    Unread,
    /// More than one member reads its output.
    SeveralReaders,
    /// It is not one blocking assignment of a whole output from an expression
    /// that computes a value and nothing else, or it waits before it evaluates.
    Shape,
    /// Its reader is not such an assignment, waits first, or is in a loop.
    ReaderShape,
    /// Another member stores into something its reader reads: a relay could
    /// queue the reader before that member's store would.
    ReaderInputs,
    /// Its reader starts before it.
    StartOrder,
    /// It absorbs another member, or its reader is absorbed itself.
    Taken,
}

fn analyze(
    ir: &IrModel,
    processes: &[ExecutionProcess],
    order: &CombinationalOrder,
) -> (MemberFusion, Vec<MemberCensus>) {
    let members = processes
        .iter()
        .enumerate()
        .filter(|(_, process)| order.rank(process) != 0)
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let mut fusion = MemberFusion::default();
    if members.is_empty() {
        return (fusion, Vec::new());
    }
    if ir.vpi_catalog || ir.waveform {
        let census = members
            .iter()
            .map(|&process| MemberCensus {
                process,
                internal: false,
                readers: Vec::new(),
                outcome: Outcome::Kept(Kept::ModelObserved),
            })
            .collect();
        return (fusion, census);
    }
    // By semantic process: its index in `processes`, when it is a member.
    let mut member_of = vec![None; ir.processes.len()];
    for &index in &members {
        member_of[processes[index].semantic_process] = Some(index);
    }
    let uses = Uses::of(ir, processes);
    let spawned = spawn_positions(ir);
    let mut census = Vec::with_capacity(members.len());
    // (spawn position, absorbed, reader, output signal, its value) of every candidate pair.
    let mut candidates = Vec::new();
    for &index in &members {
        let process = &processes[index];
        let (internal, readers, kept) = classify(ir, processes, order, &uses, &member_of, index);
        let kept = kept.or_else(|| {
            let [reader] = readers.as_slice() else {
                return Some(Kept::SeveralReaders);
            };
            let output = uses.outputs(process.semantic_process)[0];
            let Some(value) = absorbable(ir, order, &uses, process, output) else {
                return Some(Kept::Shape);
            };
            let reader_process = &processes[*reader];
            if order.in_loop(reader_process) || !reads_simply(ir, order, reader_process) {
                return Some(Kept::ReaderShape);
            }
            if order.sole_feeder(reader_process) != Some(process.semantic_process) {
                return Some(Kept::ReaderInputs);
            }
            let starts = |process: &ExecutionProcess| {
                spawned.get(ir.processes[process.semantic_process].c_name())
            };
            match (starts(process), starts(reader_process)) {
                (Some(own), Some(theirs)) if own < theirs => {
                    candidates.push((*own, index, *reader, output, value));
                    None
                }
                _ => Some(Kept::StartOrder),
            }
        });
        census.push(MemberCensus {
            process: index,
            internal,
            readers: if internal { readers } else { Vec::new() },
            // A candidate that no pair takes stays `Taken`.
            outcome: Outcome::Kept(kept.unwrap_or(Kept::Taken)),
        });
    }
    // Pairs in the order the absorbed members start; a member is either absorbed or
    // absorbs, so no fused evaluation computes a fused output. A reader has one candidate:
    // its sole feeder.
    candidates.sort_unstable_by_key(|candidate| candidate.0);
    let row_of = census
        .iter()
        .enumerate()
        .map(|(row, entry)| (entry.process, row))
        .collect::<HashMap<_, _>>();
    for (_, absorbed, reader, output, value) in candidates {
        if fusion.absorbed.contains_key(&reader)
            || fusion.fused.contains_key(&absorbed)
            || fusion.fused.contains_key(&reader)
        {
            continue;
        }
        let Some(body) = fused_body(ir, processes, order, &uses, reader, output, &value) else {
            // A read the substitution cannot replace keeps the pair apart.
            census[row_of[&absorbed]].outcome = Outcome::Kept(Kept::ReaderShape);
            continue;
        };
        fusion.absorbed.insert(absorbed, reader);
        fusion.fused.insert(reader, body);
        census[row_of[&absorbed]].outcome = Outcome::Absorbed { into: reader };
        census[row_of[&reader]].outcome = Outcome::Absorbs;
    }
    (fusion, census)
}

/// The first position of every spawned process name.
fn spawn_positions(ir: &IrModel) -> HashMap<&str, usize> {
    let mut positions = HashMap::with_capacity(ir.spawns.len());
    for (position, name) in ir.spawns.iter().enumerate() {
        positions.entry(name.as_str()).or_insert(position);
    }
    positions
}

/// Whether member `index` keeps its outputs to members of its own instance, the reader
/// members of them, and the first reason it cannot be absorbed apart from its shape.
fn classify(
    ir: &IrModel,
    processes: &[ExecutionProcess],
    order: &CombinationalOrder,
    uses: &Uses,
    member_of: &[Option<usize>],
    index: usize,
) -> (bool, Vec<usize>, Option<Kept>) {
    let process = &processes[index];
    let semantic = &ir.processes[process.semantic_process];
    let Some(instance) = semantic.instance().filter(|_| !semantic.port_link()) else {
        return (false, Vec::new(), Some(Kept::NoInstance));
    };
    let outputs = uses.outputs(process.semantic_process);
    if outputs.is_empty() || uses.array_writer[process.semantic_process] {
        return (false, Vec::new(), Some(Kept::NoSignalOutput));
    }
    let mut readers = Vec::new();
    for &output in &outputs {
        if uses.writers[output] != Who::Process(process.semantic_process as u32) {
            return (false, Vec::new(), Some(Kept::SharedOutput));
        }
        if uses.observed[output] {
            return (false, Vec::new(), Some(Kept::Observed));
        }
        if !uses.plain_storage(ir, output) {
            return (false, Vec::new(), Some(Kept::OutputStorage));
        }
        for &reader in uses.readers(output) {
            let reader = reader as usize;
            if reader == process.semantic_process {
                return (false, Vec::new(), Some(Kept::Loop));
            }
            let Some(member) = member_of[reader] else {
                return (false, Vec::new(), Some(Kept::Observed));
            };
            let other = &ir.processes[reader];
            if other.port_link() || other.instance() != Some(instance) {
                return (false, Vec::new(), Some(Kept::OtherInstance));
            }
            readers.push(member);
        }
    }
    readers.sort_unstable();
    readers.dedup();
    if readers.is_empty() {
        return (false, readers, Some(Kept::Unread));
    }
    let kept = if order.in_loop(process) {
        Some(Kept::Loop)
    } else if outputs.len() > 1 {
        Some(Kept::SeveralOutputs)
    } else {
        None
    };
    (true, readers, kept)
}

/// The value member `process` gives its only output `output` when it is one blocking
/// assignment of the whole output from an expression that computes a value and nothing else,
/// as the reader sees the output: converted to the output's type.
fn absorbable(
    ir: &IrModel,
    order: &CombinationalOrder,
    uses: &Uses,
    process: &ExecutionProcess,
    output: usize,
) -> Option<IrExpr> {
    let evaluation = order.evaluation(ir, process)?;
    if evaluation.waits_first || !evaluation.leading.is_empty() {
        return None;
    }
    let [statement] = evaluation.body else {
        return None;
    };
    let IrStmt::Assign {
        lhs: IrLhs::Whole(target),
        rhs,
        nba: false,
    } = statement.unlocated()
    else {
        return None;
    };
    if uses.storage[*target] as usize != output || rhs.fill.is_some() || !computes_only(rhs) {
        return None;
    }
    let ty = &ir.signals[output].ty;
    if ty.width() == 0 {
        return None;
    }
    let mut value = rhs.clone();
    if value.width != ty.width() || value.signed != ty.signed() {
        value = IrExpr::new(
            IrExprKind::Convert { a: Box::new(value) },
            ty.width(),
            ty.signed(),
            None,
        );
    }
    if ty.two_state() && !matches!(value.kind, IrExprKind::ToTwoState { .. }) {
        value = IrExpr::new(
            IrExprKind::ToTwoState { a: Box::new(value) },
            ty.width(),
            ty.signed(),
            None,
        );
    }
    Some(value)
}

/// Whether reader `process` is one blocking assignment from an expression that computes a
/// value and nothing else, evaluated without waiting first: an evaluation of it that finds
/// its inputs as they were stores what its targets hold and nothing else.
fn reads_simply(ir: &IrModel, order: &CombinationalOrder, process: &ExecutionProcess) -> bool {
    let Some(evaluation) = order.evaluation(ir, process) else {
        return false;
    };
    if evaluation.waits_first || !evaluation.leading.is_empty() {
        return false;
    }
    let [statement] = evaluation.body else {
        return false;
    };
    let IrStmt::Assign {
        lhs,
        rhs,
        nba: false,
    } = statement.unlocated()
    else {
        return false;
    };
    computes_only(rhs)
        && match lhs {
            IrLhs::Whole(_) | IrLhs::Part(..) => true,
            IrLhs::Bit(_, index, _) => computes_only(index),
            IrLhs::IdxPart(_, base, width, ..) => computes_only(base) && computes_only(width),
            _ => false,
        }
}

/// The evaluation of `reader` with every read of `output` replaced by `value`, or `None`
/// when a read is not a whole read of the output's type.
fn fused_body(
    ir: &IrModel,
    processes: &[ExecutionProcess],
    order: &CombinationalOrder,
    uses: &Uses,
    reader: usize,
    output: usize,
    value: &IrExpr,
) -> Option<Vec<IrStmt>> {
    let mut body = order.evaluation(ir, &processes[reader])?.body.to_vec();
    let mut whole = true;
    walk_stmts_mut(&mut body, &mut |expression| {
        let IrExprKind::SigRead(signal) = expression.kind else {
            return;
        };
        if uses.storage.get(signal).map(|&storage| storage as usize) != Some(output) {
            return;
        }
        if expression.width != value.width
            || expression.signed != value.signed
            || expression.fill.is_some()
        {
            whole = false;
            return;
        }
        *expression = value.clone();
    });
    whole.then_some(body)
}

/// Whether `expression` only computes a packed value from storage and constants: no call,
/// no message, no store, no array or object access.
fn computes_only(expression: &IrExpr) -> bool {
    match &expression.kind {
        IrExprKind::Const(_) | IrExprKind::SigRead(_) | IrExprKind::Fill(_) => true,
        IrExprKind::Bin { a, b, .. } => computes_only(a) && computes_only(b),
        IrExprKind::Un { a, .. }
        | IrExprKind::Resize { a }
        | IrExprKind::Convert { a }
        | IrExprKind::ToTwoState { a } => computes_only(a),
        IrExprKind::Mux { sel, a, b } => computes_only(sel) && computes_only(a) && computes_only(b),
        IrExprKind::Concat { parts } | IrExprKind::Replicate { parts, .. } => {
            parts.iter().all(computes_only)
        }
        IrExprKind::BitSel { base, idx } => computes_only(base) && computes_only(idx),
        IrExprKind::PartSel { base, .. } => computes_only(base),
        IrExprKind::IdxPartSel {
            base,
            base_idx,
            width_expr,
            ..
        } => computes_only(base) && computes_only(base_idx) && computes_only(width_expr),
        _ => false,
    }
}

/// Who reads or writes a storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    Nobody,
    Process(u32),
    Many,
}

impl Who {
    fn join(self, other: Who) -> Who {
        match (self, other) {
            (Who::Nobody, who) | (who, Who::Nobody) => who,
            (Who::Process(a), Who::Process(b)) if a == b => self,
            _ => Who::Many,
        }
    }
}

/// The storage-walk recorder: who reads and writes each storage (a signal and every
/// signal of its C name), by semantic process.
struct Uses {
    names: SignalNames,
    /// By signal: the first signal of its C name.
    storage: Vec<u32>,
    /// The process whose body, sensitivity list or trigger the walk is in.
    current: Option<u32>,
    /// (storage, process) of every read in a process, sorted and unique once built.
    reads: Vec<(u32, u32)>,
    /// `reads` by storage: `reads[read_starts[s]..read_starts[s + 1]]`.
    read_starts: Vec<u32>,
    /// (process, storage) of every store of a process, sorted and unique once built.
    stores: Vec<(u32, u32)>,
    store_starts: Vec<u32>,
    /// By storage.
    writers: Vec<Who>,
    /// By storage: read outside every process (an assertion, a subroutine, a monitor
    /// registration, a clocking block, the runtime).
    observed: Vec<bool>,
    /// By semantic process: it stores into an array.
    array_writer: Vec<bool>,
}

impl Uses {
    fn of(ir: &IrModel, processes: &[ExecutionProcess]) -> Self {
        let names = SignalNames::new(&ir.signals);
        let storage = ir
            .signals
            .iter()
            .enumerate()
            .map(|(index, signal)| names.get(signal.c_name()).unwrap_or(index) as u32)
            .collect::<Vec<_>>();
        let mut uses = Self {
            names,
            storage,
            current: None,
            reads: Vec::new(),
            read_starts: Vec::new(),
            stores: Vec::new(),
            store_starts: Vec::new(),
            writers: vec![Who::Nobody; ir.signals.len()],
            observed: vec![false; ir.signals.len()],
            array_writer: vec![false; ir.processes.len()],
        };
        walk_storage_references(ir, Some(processes), &mut uses);
        uses.reads.sort_unstable();
        uses.reads.dedup();
        uses.read_starts = starts(
            uses.reads.iter().map(|(storage, _)| *storage),
            ir.signals.len(),
        );
        uses.stores.sort_unstable();
        uses.stores.dedup();
        uses.store_starts = starts(
            uses.stores.iter().map(|(process, _)| *process),
            ir.processes.len(),
        );
        uses
    }

    /// The processes that read `storage`.
    fn readers(&self, storage: usize) -> impl Iterator<Item = &u32> {
        let range = self.read_starts[storage] as usize..self.read_starts[storage + 1] as usize;
        self.reads[range].iter().map(|(_, process)| process)
    }

    /// The storages process `semantic` stores into.
    fn outputs(&self, semantic: usize) -> Vec<usize> {
        let range = self.store_starts[semantic] as usize..self.store_starts[semantic + 1] as usize;
        self.stores[range]
            .iter()
            .map(|(_, storage)| *storage as usize)
            .collect()
    }

    /// Whether `storage` is a packed variable or a net stored as one: no alias view, net
    /// resolution or reference alias reads it apart from its signal.
    fn plain_storage(&self, ir: &IrModel, storage: usize) -> bool {
        let signal = &ir.signals[storage];
        !matches!(signal.ty, crate::sim::ir::IrType::Real { .. })
            && signal.net_alias().is_empty()
            && signal.net_driver().is_none()
            && signal.alias.is_none()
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

impl StorageRefs for Uses {
    fn names(&self) -> &SignalNames {
        &self.names
    }

    fn read(&mut self, signal: usize) {
        let Some(&storage) = self.storage.get(signal) else {
            return;
        };
        match self.current {
            Some(process) => self.reads.push((storage, process)),
            None => self.observed[storage as usize] = true,
        }
    }

    fn write(&mut self, signal: usize) {
        let Some(&storage) = self.storage.get(signal) else {
            return;
        };
        let who = self.current.map_or(Who::Many, Who::Process);
        self.writers[storage as usize] = self.writers[storage as usize].join(who);
        if let Some(process) = self.current {
            self.stores.push((process, storage));
        }
    }

    fn body(&mut self, process: Option<usize>) {
        self.current = process.map(|process| process as u32);
    }

    fn sensitivity(&mut self, process: Option<usize>) {
        self.current = process.map(|process| process as u32);
    }

    fn initializer(&mut self, signal: usize, before_processes: bool) {
        // An initializer that runs before every process is no writer (T0-D1).
        if !before_processes {
            if let Some(&storage) = self.storage.get(signal) {
                self.writers[storage as usize] = Who::Many;
            }
        }
    }

    fn array_write(&mut self, _array: usize) {
        if let Some(process) = self.current {
            self.array_writer[process as usize] = true;
        }
    }

    fn array_initializer(&mut self, _array: usize, _before_processes: bool) {}
}

#[cfg(test)]
mod tests;
