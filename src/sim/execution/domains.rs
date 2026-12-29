//! Clock domains: the plain clocked processes one waiter wakes together.
//!
//! A domain member is an `always @(e) s` or `always_ff @(e) s` procedure whose only
//! suspension is that edge control. Members whose lists name the same storage and edges
//! share one waiter (`scheduler/domains.c`), and one turn runs every member in spawn order
//! (decision T1-D16), each keeping its own coroutine, frame, random stream, step budget and
//! name. A member qualifies only when no process outside the domain could observe the gap
//! between two members' turns: its blocking stores reach only private packed variables,
//! every other store is nonblocking, and it does no trigger, fork, `disable`, process
//! control, wait, store through a call, or foreign or system call other than a print.
//! Prints and nonblocking assignments keep their order within a member and spawn order
//! between members.

use std::collections::{HashMap, HashSet};

use super::{ExecutionEffect, ExecutionProcess, ExecutionTerminator, ScheduleRegion};
use crate::sim::ir::{
    IrCoverageStmt, IrDependency, IrLhs, IrModel, IrProcessKind, IrShape, IrStmt, IrWaitSrc,
};
use crate::sim::opt::{walk_storage_references, SignalNames, StorageRefs};

mod copies;
pub(super) use copies::wait_on_first_copies;

/// Which processes are clock domain members.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClockDomains {
    /// By lowered process (`ExecutionProcess::semantic_process`).
    members: Vec<bool>,
    count: usize,
    /// The members whose idle turns may be skipped, by lowered process, with
    /// the storage the runtime watches for each (`execution/domain_skip.rs`).
    skips: HashMap<usize, Vec<IrDependency>>,
}

/// What an effect walk of a statement covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reach {
    /// The statement and every statement it contains.
    Statement,
    /// Only the expressions of the statement itself.
    Expressions,
}

impl ClockDomains {
    /// Whether `process` joins the domain of its event control.
    pub fn is_member(&self, process: &ExecutionProcess) -> bool {
        self.members
            .get(process.semantic_process)
            .copied()
            .unwrap_or(false)
    }

    /// How many processes are members.
    pub fn members(&self) -> usize {
        self.count
    }

    /// What member `process` reads and writes, when its idle turns may be
    /// skipped (`OptConfig::skip_idle`).
    pub fn skip_reads(&self, process: &ExecutionProcess) -> Option<&[IrDependency]> {
        self.skips.get(&process.semantic_process).map(Vec::as_slice)
    }

    /// How many members may skip their idle turns.
    pub fn skippable(&self) -> usize {
        self.skips.len()
    }

    /// Every dependency of the members' read sets.
    pub fn skip_dependencies(&self) -> impl Iterator<Item = &IrDependency> {
        self.skips.values().flatten()
    }

    pub(super) fn set_skips(&mut self, skips: HashMap<usize, Vec<IrDependency>>) {
        self.skips = skips;
    }

    /// The members of `processes`. `effects` gives the effects of a
    /// statement, where a call of a function that keeps nothing between
    /// calls counts as its body.
    pub(super) fn of(
        ir: &IrModel,
        processes: &[ExecutionProcess],
        mut effects: impl FnMut(&IrStmt, Reach) -> Vec<ExecutionEffect>,
    ) -> Self {
        let mut members = vec![false; ir.processes.len()];
        // An application may read, write, force or watch any variable and
        // call back between two processes' turns.
        if ir.vpi_catalog {
            return Self {
                members,
                ..Self::default()
            };
        }
        let candidates = processes
            .iter()
            .filter(|process| candidate(ir, process, &mut effects))
            .map(|process| process.semantic_process)
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            return Self {
                members,
                ..Self::default()
            };
        }
        let access = Access::of(ir, processes, &candidates);
        let mut count = 0;
        for process in candidates {
            if access.private_stores(ir, process) {
                members[process] = true;
                count += 1;
            }
        }
        Self {
            members,
            count,
            skips: HashMap::new(),
        }
    }
}

/// Whether `process` has the shape of a member and only the effects one may
/// have; its stores are checked against the other processes afterwards
/// ([`Access::private_stores`]).
fn candidate(
    ir: &IrModel,
    process: &ExecutionProcess,
    effects: &mut impl FnMut(&IrStmt, Reach) -> Vec<ExecutionEffect>,
) -> bool {
    let Some(semantic) = ir.processes.get(process.semantic_process) else {
        return false;
    };
    // An `always @(e) s` procedure starts before every process that could
    // store anything at time 0 (T0-D2), so each member has joined its domain
    // before the domain can wake. Program and checker processes run in the
    // Reactive region set.
    if !semantic.armed()
        || process.region != ScheduleRegion::Active
        || semantic.is_program()
        || semantic.is_checker()
        || semantic.callback_host()
        || !matches!(
            semantic.kind(),
            IrProcessKind::Always | IrProcessKind::FlipFlop
        )
        || !matches!(semantic.shape(), IrShape::Loop)
    {
        return false;
    }
    let [block] = process.blocks.as_slice() else {
        return false;
    };
    if process.entry != 0 || block.terminator != (ExecutionTerminator::Jump { target: 0 }) {
        return false;
    }
    let Some(body) = waits_on_edges_first(&block.operations) else {
        return false;
    };
    body.iter().all(|statement| admitted(statement, effects))
}

/// The statements after the event control of an `always @(e) s` loop whose
/// control is an edge list over signals: it stands first (a statement
/// coverage counter in front of it only counts), is evaluated by the
/// runtime from the signals alone (no `iff`, no expression), and is never
/// refreshed by the process after a suspension.
pub(super) fn waits_on_edges_first(operations: &[IrStmt]) -> Option<&[IrStmt]> {
    let wait = operations
        .iter()
        .position(|operation| !operation.is_statement_hit())?;
    match operations[wait].unlocated() {
        IrStmt::WaitEvents {
            specs,
            refresh: false,
            gate_at_write: false,
        } if !specs.is_empty()
            && specs
                .iter()
                .all(|(source, _)| matches!(source, IrWaitSrc::Sig(_))) =>
        {
            Some(&operations[wait + 1..])
        }
        _ => None,
    }
}

/// The effects a member's statements may have: stores, nonblocking
/// assignments, and an end of the run by a loop's step budget.
fn ordinary(effects: &[ExecutionEffect]) -> bool {
    effects.iter().all(|effect| {
        matches!(
            effect,
            ExecutionEffect::ImmediateStore
                | ExecutionEffect::EnqueueUpdate(ScheduleRegion::NonblockingAssign)
                | ExecutionEffect::Terminate
        )
    })
}

/// Whether a member may contain `statement`: control flow, assignments,
/// prints and immediate assertions whose expressions only read and store,
/// and calls of functions that keep nothing between calls. Everything else,
/// including every statement kind added later, keeps the process out.
fn admitted(
    statement: &IrStmt,
    effects: &mut impl FnMut(&IrStmt, Reach) -> Vec<ExecutionEffect>,
) -> bool {
    let statement = statement.unlocated();
    let all = |body: &[IrStmt], effects: &mut _| {
        body.iter().all(|statement| admitted(statement, effects))
    };
    match statement {
        IrStmt::Nop | IrStmt::Label(_) | IrStmt::Goto(_) => true,
        IrStmt::Coverage(operation) => {
            matches!(operation.as_ref(), IrCoverageStmt::StatementHit { .. })
        }
        IrStmt::Block(body) | IrStmt::ActivationScope { body, .. } => all(body, effects),
        IrStmt::If { then_, els, .. } => {
            ordinary(&effects(statement, Reach::Expressions))
                && all(then_, effects)
                && els.as_deref().is_none_or(|els| all(els, effects))
        }
        IrStmt::Case { items, .. } => {
            ordinary(&effects(statement, Reach::Expressions))
                && items.iter().all(|item| all(item.body(), effects))
        }
        IrStmt::While { body, .. } | IrStmt::Repeat { body, .. } => {
            ordinary(&effects(statement, Reach::Expressions)) && all(body, effects)
        }
        IrStmt::For {
            init, incr, body, ..
        } => {
            ordinary(&effects(statement, Reach::Expressions))
                && all(init, effects)
                && all(incr, effects)
                && all(body, effects)
        }
        // Prints keep their order within the member; their arguments only
        // read. A fatal severity ends the run, which the turn of the next
        // member would then outlive.
        IrStmt::Display { .. } | IrStmt::DisplayTyped { .. } => {
            ordinary(&effects(statement, Reach::Expressions))
        }
        IrStmt::Severity { level, .. } => {
            !level.is_fatal() && ordinary(&effects(statement, Reach::Expressions))
        }
        IrStmt::ImmediateAssertion {
            if_true, if_false, ..
        } => {
            ordinary(&effects(statement, Reach::Expressions))
                && if_true.as_deref().is_none_or(|body| all(body, effects))
                && if_false.as_deref().is_none_or(|body| all(body, effects))
        }
        // [`Access`] checks one root per assignment: a stream target is
        // several, a reference's is unknown.
        IrStmt::Assign { lhs, .. } | IrStmt::DelayedAssign { lhs, .. } => {
            single_root(lhs) && ordinary(&effects(statement, Reach::Statement))
        }
        IrStmt::DeclLocal { .. } | IrStmt::Call(_) => {
            ordinary(&effects(statement, Reach::Statement))
        }
        _ => false,
    }
}

/// Whether `lhs` stores into one signal, array or local it names.
fn single_root(lhs: &IrLhs) -> bool {
    match lhs {
        IrLhs::PackedSelect { target, .. } | IrLhs::TaggedSelect { target, .. } => {
            single_root(target)
        }
        IrLhs::Whole(_)
        | IrLhs::WholeRef { .. }
        | IrLhs::Bit(..)
        | IrLhs::Part(..)
        | IrLhs::IdxPart(..)
        | IrLhs::ArrayElem { .. } => true,
        IrLhs::Ref { .. } | IrLhs::Stream { .. } => false,
    }
}

/// Who reads or stores into one storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    Nobody,
    Process(usize),
    /// Two processes, or anything that is no process body: a subroutine, a
    /// helper of a process, an initializer that runs as a process, the
    /// runtime (a timing check, a monitor, an assertion).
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

/// The storage-walk recorder: who reads each storage, who stores into it
/// with a blocking store, and what each candidate stores into.
struct Access {
    names: SignalNames,
    /// By signal: the first signal of its C name (port collapse joins
    /// signals into one storage).
    storage: Vec<usize>,
    /// By storage.
    readers: Vec<Who>,
    writers: Vec<Who>,
    /// By candidate process: the storages its body stores into with a
    /// blocking store, those it stores into at all, and the arrays it
    /// updates with nonblocking assignments.
    candidates: HashMap<usize, Stores>,
    /// The process whose body the walk is in.
    process: Option<usize>,
    /// The signal the nonblocking assignment the walk is in updates.
    updated: Option<usize>,
    updated_array: Option<usize>,
}

#[derive(Default)]
struct Stores {
    blocking: Vec<usize>,
    all: HashSet<usize>,
    updated_arrays: HashSet<usize>,
    /// A blocking store into an array, through a reference or of a kind
    /// the walk cannot attribute.
    opaque: bool,
}

impl Access {
    fn of(ir: &IrModel, processes: &[ExecutionProcess], candidates: &[usize]) -> Self {
        let names = SignalNames::new(&ir.signals);
        let storage = ir
            .signals
            .iter()
            .enumerate()
            .map(|(index, signal)| names.get(&signal.c_name).unwrap_or(index))
            .collect::<Vec<_>>();
        let mut access = Self {
            names,
            storage,
            readers: vec![Who::Nobody; ir.signals.len()],
            writers: vec![Who::Nobody; ir.signals.len()],
            candidates: candidates
                .iter()
                .map(|&process| (process, Stores::default()))
                .collect(),
            process: None,
            updated: None,
            updated_array: None,
        };
        walk_storage_references(ir, Some(processes), &mut access);
        access
    }

    fn who(&self) -> Who {
        self.process.map_or(Who::Many, Who::Process)
    }

    /// Whether candidate `process` stores with blocking stores only into
    /// variables that no other process reads or stores into and nothing
    /// but a process reads, and stores through no call: every storage its
    /// typed write set names is one its body stores into itself.
    fn private_stores(&self, ir: &IrModel, process: usize) -> bool {
        let Some(stores) = self.candidates.get(&process) else {
            return false;
        };
        if stores.opaque {
            return false;
        }
        let own = Who::Process(process);
        let private = stores.blocking.iter().all(|&storage| {
            ir.signals[storage].is_variable()
                && self.readers[storage].join(own) == own
                && self.writers[storage] == own
        });
        private
            && ir.processes[process]
                .writes()
                .iter()
                .all(|dependency| self.stored_by(dependency, stores))
    }

    /// Whether the body of a candidate stores into what `dependency` names.
    fn stored_by(&self, dependency: &IrDependency, stores: &Stores) -> bool {
        match dependency {
            IrDependency::PackedRange { storage, .. } => self.stored_by(storage, stores),
            IrDependency::Scalar(name) | IrDependency::Real(name) => self
                .names
                .get(name)
                .is_some_and(|signal| stores.all.contains(&self.storage[signal])),
            IrDependency::ArrayElement { array, .. } | IrDependency::ArrayContents(array) => {
                stores.updated_arrays.contains(array)
            }
            _ => false,
        }
    }
}

/// The signal or array a nonblocking assignment's target names.
fn update_root(lhs: &IrLhs) -> (Option<usize>, Option<usize>) {
    match lhs {
        IrLhs::Whole(signal)
        | IrLhs::Bit(signal, ..)
        | IrLhs::Part(signal, ..)
        | IrLhs::IdxPart(signal, ..) => (Some(*signal), None),
        IrLhs::PackedSelect { target, .. } | IrLhs::TaggedSelect { target, .. } => {
            update_root(target)
        }
        IrLhs::ArrayElem { arr, .. } => (None, Some(*arr)),
        IrLhs::WholeRef { .. } | IrLhs::Ref { .. } | IrLhs::Stream { .. } => (None, None),
    }
}

impl StorageRefs for Access {
    fn names(&self) -> &SignalNames {
        &self.names
    }

    fn read(&mut self, signal: usize) {
        let who = self.who();
        if let Some(&storage) = self.storage.get(signal) {
            self.readers[storage] = self.readers[storage].join(who);
        }
    }

    fn write(&mut self, signal: usize) {
        let Some(&storage) = self.storage.get(signal) else {
            return;
        };
        let nonblocking = self.updated == Some(signal);
        if nonblocking {
            // The assignment's own target; any further store of the
            // statement (an output actual of a call in it) is blocking.
            self.updated = None;
        } else {
            self.writers[storage] = self.writers[storage].join(self.who());
        }
        if let Some(stores) = self
            .process
            .and_then(|process| self.candidates.get_mut(&process))
        {
            stores.all.insert(storage);
            if !nonblocking {
                stores.blocking.push(storage);
            }
        }
    }

    fn statement(&mut self, statement: &IrStmt) {
        (self.updated, self.updated_array) = match statement {
            IrStmt::Assign { lhs, nba: true, .. } | IrStmt::DelayedAssign { lhs, .. } => {
                update_root(lhs)
            }
            _ => (None, None),
        };
    }

    fn body(&mut self, process: Option<usize>) {
        self.process = process;
        self.updated = None;
        self.updated_array = None;
    }

    fn initializer(&mut self, signal: usize, before_processes: bool) {
        // An initializer that runs before every process is no writer.
        if !before_processes {
            if let Some(&storage) = self.storage.get(signal) {
                self.writers[storage] = Who::Many;
            }
        }
    }

    fn array_write(&mut self, array: usize) {
        let Some(stores) = self
            .process
            .and_then(|process| self.candidates.get_mut(&process))
        else {
            return;
        };
        if self.updated_array == Some(array) {
            self.updated_array = None;
            stores.updated_arrays.insert(array);
        } else {
            stores.opaque = true;
        }
    }

    fn array_initializer(&mut self, _array: usize, _before_processes: bool) {}
}

#[cfg(test)]
mod tests;
