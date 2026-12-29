//! Port copies that follow their source in step: the members whose lists name such
//! copies of one source wait on its first copy, so they form one domain (decision T1-D16).
//!
//! A copy is the sink of a port link member whose evaluation stores one value computed
//! from its source alone into the whole sink, which nothing else writes or initializes and
//! which starts at its type's default. A port stays such a link where sharing the source
//! would show at time 0 (decisions A21-D1, A21-D2) or where the two sides differ in type.
//! Two copies are in step when their links compute the same value the same way from one
//! source, or from two copies in step, at one rank outside every loop of the logic: the
//! writes that mark one link then mark all of them, one settle evaluates all of them
//! before any other Active process runs (T1-D15), and the copies start equal. At each
//! check every copy of a class therefore changes from the same value to the same value
//! as its first copy, the one whose link comes first, also at time 0: an edge on one is an
//! edge on all. A member that waits on the first copy in place of its own wakes in the
//! same time step, in the same Active pass and on the same edge, and reads its own copy,
//! which that settle has updated too; only its place among the other processes woken in
//! that pass moves to where the first copy wakes it, an order 4.7 leaves open.

use std::collections::HashMap;

use super::super::domain_skip::{statements_pure, Uses};
use super::{ClockDomains, Who};
use crate::sim::execution::{CombinationalOrder, ExecutionProcess, ExecutionTerminator};
use crate::sim::execution::{ScheduleRegion, TriggerPlan};
use crate::sim::ir::{IrEdge, IrExpr, IrExprKind, IrLhs, IrModel, IrStmt, IrType, IrWaitSrc};
use crate::sim::opt::{walk_expr_mut, walk_storage_references, SignalNames, StorageRefs};

/// Point every signal of a member's list that is a copy with others in step at the first
/// copy of its class (module docs). A list that would then name one signal twice with
/// one edge keeps its own copies.
pub(in crate::sim::execution) fn wait_on_first_copies(
    ir: &IrModel,
    processes: &mut [ExecutionProcess],
    domains: &ClockDomains,
    combinational: &CombinationalOrder,
) {
    if domains.members() == 0 {
        return;
    }
    let names = SignalNames::new(&ir.signals);
    let storage = ir
        .signals
        .iter()
        .enumerate()
        .map(|(index, signal)| names.get(&signal.c_name).unwrap_or(index))
        .collect::<Vec<_>>();
    let mut links = copy_links(ir, processes, combinational, &names, &storage);
    if links.is_empty() || !members_wait_on_sinks(processes, domains, &links, &names, &storage) {
        return;
    }
    let mut recorder = Stores {
        names,
        storage,
        stored: vec![Who::Nobody; ir.signals.len()],
        initialized: vec![false; ir.signals.len()],
        process: None,
    };
    walk_storage_references(ir, Some(processes), &mut recorder);
    links.retain(|link| {
        recorder.stored[link.sink] == Who::Process(link.process) && !recorder.initialized[link.sink]
    });
    let first = first_copies(ir, links);
    if first.is_empty() {
        return;
    }
    for process in processes.iter_mut() {
        if !domains.is_member(process) {
            continue;
        }
        let Some(specs) = process
            .blocks
            .first_mut()
            .and_then(|block| member_list_mut(&mut block.operations))
        else {
            continue;
        };
        let renamed = specs
            .iter()
            .map(|(source, edge)| match source {
                IrWaitSrc::Sig(name) => (
                    IrWaitSrc::Sig(first.get(name).unwrap_or(name).clone()),
                    *edge,
                ),
                other => (other.clone(), *edge),
            })
            .collect::<Vec<_>>();
        let unique = renamed
            .iter()
            .enumerate()
            .all(|(index, spec)| !renamed[..index].contains(spec));
        if unique {
            *specs = renamed;
        }
    }
}

/// A port link member that computes its sink from one source alone.
struct Link {
    /// The link's lowered process.
    process: usize,
    rank: u32,
    /// Storages (the first signal of each C name).
    source: usize,
    sink: usize,
    ty: IrType,
    /// The stored value, its reads of the source made one placeholder.
    value: IrExpr,
}

/// The port link members, outside every loop of the logic, whose one dependency is a
/// whole signal and whose evaluation is one blocking store into a whole sink of a value
/// that reads that signal alone, through operators and conversions; the sink is plain
/// storage of its own that starts at its type's default.
fn copy_links(
    ir: &IrModel,
    processes: &mut [ExecutionProcess],
    combinational: &CombinationalOrder,
    names: &SignalNames,
    storage: &[usize],
) -> Vec<Link> {
    let cell_stored = ir.cell_stored_signals();
    let mut links = Vec::new();
    for process in processes.iter_mut() {
        let rank = combinational.rank(process);
        if rank == 0
            || combinational.in_loop(process)
            || !ir
                .processes
                .get(process.semantic_process)
                .is_some_and(|semantic| semantic.port_link())
        {
            continue;
        }
        let semantic = process.semantic_process;
        let [block] = process.blocks.as_mut_slice() else {
            continue;
        };
        let ExecutionTerminator::Suspend {
            trigger: TriggerPlan::Signals(reads),
            resume: 0,
            region: ScheduleRegion::Active,
        } = &block.terminator
        else {
            continue;
        };
        let [crate::sim::ir::IrDependency::Scalar(name)] = reads.as_slice() else {
            continue;
        };
        let Some(source) = names.get(name).map(|signal| storage[signal]) else {
            continue;
        };
        let Some((sink, value)) = stored_value(&block.operations) else {
            continue;
        };
        let mut uses = Uses::default();
        if !statements_pure(&ir.arrays, &mut block.operations, &mut uses)
            || !uses.callees.is_empty()
            || !uses.arrays.is_empty()
            || !uses.reads.iter().all(|read| storage[read.signal] == source)
        {
            continue;
        }
        let Some(signal) = ir.signals.get(sink) else {
            continue;
        };
        if storage[sink] != sink
            || sink == source
            || signal.fixed_default.is_some()
            || signal.net_driver.is_some()
            || !signal.net_alias.is_empty()
            || cell_stored[sink]
        {
            continue;
        }
        links.push(Link {
            process: semantic,
            rank,
            source,
            sink,
            ty: signal.ty,
            value,
        });
    }
    links
}

/// The sink of a body that is one blocking store into a whole signal, with the stored
/// value, its signal reads made one placeholder.
fn stored_value(body: &[IrStmt]) -> Option<(usize, IrExpr)> {
    let [statement] = body else {
        return None;
    };
    match statement.unlocated() {
        IrStmt::Block(body) => stored_value(body),
        IrStmt::Assign {
            lhs: IrLhs::Whole(sink),
            rhs,
            nba: false,
        } => {
            let mut value = rhs.clone();
            walk_expr_mut(&mut value, &mut |expression| {
                if let IrExprKind::SigRead(signal) = &mut expression.kind {
                    *signal = usize::MAX;
                }
            });
            Some((*sink, value))
        }
        _ => None,
    }
}

/// Whether some member's list names the sink of one of `links`.
fn members_wait_on_sinks(
    processes: &[ExecutionProcess],
    domains: &ClockDomains,
    links: &[Link],
    names: &SignalNames,
    storage: &[usize],
) -> bool {
    let sinks = links
        .iter()
        .map(|link| link.sink)
        .collect::<std::collections::HashSet<_>>();
    processes
        .iter()
        .filter(|process| domains.is_member(process))
        .filter_map(|process| member_list(&process.blocks.first()?.operations))
        .flatten()
        .any(|(source, _)| match source {
            IrWaitSrc::Sig(name) => names
                .get(name)
                .is_some_and(|signal| sinks.contains(&storage[signal])),
            _ => false,
        })
}

/// A class of links of one source and rank: the sink type, the stored value and the
/// class.
type Shape = (IrType, IrExpr, usize);

/// What a link reads: a storage, or the copies of one class.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Storage(usize),
    Class(usize),
}

/// By sink C name, the C name of the first copy of its class, for every class of two or
/// more copies. A link joins the class of its source's class (or storage), rank, sink type
/// and value; links are taken by rank, so a copy's class is known before its readers'.
fn first_copies(ir: &IrModel, mut links: Vec<Link>) -> HashMap<String, String> {
    links.sort_by_key(|link| (link.rank, link.process));
    let mut class_of: HashMap<usize, usize> = HashMap::new();
    let mut classes: HashMap<(Source, u32), Vec<Shape>> = HashMap::new();
    // By class: its first copy's sink, and every copy's sink.
    let mut copies: Vec<(usize, Vec<usize>)> = Vec::new();
    for link in links {
        let source = class_of
            .get(&link.source)
            .map_or(Source::Storage(link.source), |class| Source::Class(*class));
        let shapes = classes.entry((source, link.rank)).or_default();
        let class = match shapes
            .iter()
            .find(|(ty, value, _)| *ty == link.ty && *value == link.value)
        {
            Some((_, _, class)) => *class,
            None => {
                let class = copies.len();
                copies.push((link.sink, Vec::new()));
                shapes.push((link.ty, link.value, class));
                class
            }
        };
        copies[class].1.push(link.sink);
        class_of.insert(link.sink, class);
    }
    let mut first = HashMap::new();
    for (lead, sinks) in copies.into_iter().filter(|(_, sinks)| sinks.len() > 1) {
        let lead = &ir.signals[lead].c_name;
        for sink in sinks {
            first.insert(ir.signals[sink].c_name.clone(), lead.clone());
        }
    }
    first
}

/// The edge list a member waits on first (`super::waits_on_edges_first`).
fn member_list(operations: &[IrStmt]) -> Option<&[(IrWaitSrc, IrEdge)]> {
    let wait = operations
        .iter()
        .position(|operation| !operation.is_statement_hit())?;
    match operations[wait].unlocated() {
        IrStmt::WaitEvents { specs, .. } => Some(specs),
        _ => None,
    }
}

fn member_list_mut(operations: &mut [IrStmt]) -> Option<&mut Vec<(IrWaitSrc, IrEdge)>> {
    let wait = operations
        .iter()
        .position(|operation| !operation.is_statement_hit())?;
    match operations[wait].unlocated_mut() {
        IrStmt::WaitEvents { specs, .. } => Some(specs),
        _ => None,
    }
}

/// The storage-walk recorder: who stores into each storage at all, and which storages
/// an initializer sets.
struct Stores {
    names: SignalNames,
    storage: Vec<usize>,
    stored: Vec<Who>,
    initialized: Vec<bool>,
    process: Option<usize>,
}

impl StorageRefs for Stores {
    fn names(&self) -> &SignalNames {
        &self.names
    }

    fn read(&mut self, _signal: usize) {}

    fn write(&mut self, signal: usize) {
        if let Some(&storage) = self.storage.get(signal) {
            let who = self.process.map_or(Who::Many, Who::Process);
            self.stored[storage] = self.stored[storage].join(who);
        }
    }

    fn body(&mut self, process: Option<usize>) {
        self.process = process;
    }

    fn initializer(&mut self, signal: usize, _before_processes: bool) {
        if let Some(&storage) = self.storage.get(signal) {
            self.initialized[storage] = true;
        }
    }
}
