//! Clock domain members whose idle turns the runtime may skip (`OptConfig::skip_idle`).
//!
//! The runtime (`rt/scheduler/domains.c`, "Skipping idle turns") passes over a member's
//! turn when nothing its read set names changed since its last turn and that turn held no
//! nonblocking update. That is exact only when the turn computes its effects from that set
//! alone and every write of the set reaches the runtime's marks. A member qualifies only on
//! static facts that show both; anything unknown keeps it out:
//!
//! - its statement and the functions it calls read nothing but signals, cells of
//!   fixed arrays, locals and constants and do nothing a skipped turn would drop: no
//!   time, sampled value, random stream, runtime query, other array, container, object,
//!   event or sequence state, foreign or virtual call, call output, print, severity task,
//!   `unique` or `priority` check, immediate assertion or coverage counter, and a called
//!   function stores only into its own automatic locals;
//! - the read set is every signal those bodies read (`IrExprKind::SigRead`), whole, or as
//!   the bit ranges lowering's read walk found (`IrProcess::member_reads`) when the bodies
//!   read it only through constant selects; the contents of every array they read a cell
//!   of (`IrExprKind::ArrayRead`), which then keeps a contents marker that every change of
//!   a cell toggles (`codegen/lowering/array_markers.rs`). A net alias view it reads is
//!   watched at its visible cell ([`IrModel::dependency_name`]), which only the runtime's
//!   refresh writes, through the publishing path, whenever a bound net changes: every net
//!   write, driver commit, force and release refreshes it (`rt/scheduler/nets.c`,
//!   `force.c`). No other signal it reads or assigns shares storage with a view or is
//!   stored in a fixed array's cells, and each array is packed
//!   model storage (no net, real, activation or bound array) whose marker costs no store
//!   of a running model: one that keeps a marker anyway (another dependency names its
//!   contents) or that only `initial` procedures store into. A small dense array is
//!   watched cell by cell instead (`IrDependency::ArrayElement`, at most
//!   [`WATCHED_CELLS`] cells); a larger one keeps the member out. A dense array that
//!   running processes store and the bodies read only at constant cells is watched at
//!   those cells alone, whatever its size, and a cell no assignment stores stays out;
//! - no other process or subroutine assigns what it assigns, a signal, an array it
//!   stores cells of, or a cell of an array every assignment of which selects a constant
//!   cell (the cells of such an array are separate targets), so a queued update of
//!   another writer never competes with one it would have issued;
//! - every write of a signal or array it reads or assigns is an assignment's own target
//!   (a nonblocking, blocking or continuous assignment), which generated code stores
//!   through the publishing or marking paths; a call's output, a reference actual, a force or
//!   release, a system task or file read, a virtual interface, a timing check notifier, a
//!   UDP or clocking drive, an initializer that runs as a process or any write the storage
//!   walk reports outside an assignment keeps the readers out, save a force or release of
//!   a net alias view, which forces the view's nets;
//! - the model has no writer the storage walk does not report: no switch network, module
//!   path, SDF annotation, randomization, checker free variable, DPI export or VPI
//!   application.
//!
//! Storage and arrays nothing stores into after the initializers never change and stay out
//! of the set. Neither do the targets the member alone stores into, unless it reads them:
//! only its own turns change them, and a turn it skips would store the values they hold
//! already. The result changes no IR; the emitter names the read set at the member's join.

use std::collections::{HashMap, HashSet};

use super::domains::{waits_on_edges_first, ClockDomains};
use super::ExecutionProcess;
use crate::sim::ir::{
    IrArray, IrCallArg, IrDependency, IrExpr, IrExprKind, IrLhs, IrModel, IrProcessKind, IrStmt,
    IrSysFunc, IrType,
};
use crate::sim::opt::{
    walk_expr_mut, walk_stmts_mut, walk_storage_references, SignalNames, StorageRefs,
};

/// The members of `domains` whose idle turns may be skipped, with the read sets the
/// runtime watches for them (what each turn reads that something else may change). Takes
/// the read ranges lowering left on the processes. A set that names an array's contents needs the
/// array's contents marker ([`crate::sim::ir::IrArray::contents_marker`]).
pub(super) fn skippable(
    ir: &mut IrModel,
    processes: &mut [ExecutionProcess],
    domains: &ClockDomains,
) -> HashMap<usize, Vec<IrDependency>> {
    let mut hints = ir
        .processes
        .iter_mut()
        .map(|process| process.member_reads.take())
        .collect::<Vec<_>>();
    let mut skippable = HashMap::new();
    if domains.members() == 0 || !model_admits(ir) {
        return skippable;
    }
    let writers = Writers::of(ir, processes);
    let mut functions = Functions::new(ir.funcs.len());
    for process in processes.iter_mut() {
        if !domains.is_member(process) {
            continue;
        }
        let index = process.semantic_process;
        let [block] = process.blocks.as_mut_slice() else {
            continue;
        };
        let Some(body) = waits_on_edges_first(&block.operations).map(<[IrStmt]>::len) else {
            continue;
        };
        let start = block.operations.len() - body;
        let mut uses = Uses::default();
        if !statements_pure(&ir.arrays, &mut block.operations[start..], &mut uses) {
            continue;
        }
        let Some(called) = functions.reach(ir, &writers.names, &uses.callees) else {
            continue;
        };
        for &function in &called {
            uses.reads.extend_from_slice(functions.reads(function));
            uses.arrays.extend_from_slice(functions.arrays(function));
        }
        let Some(written) = writers.assigned_by(ir, &block.operations[start..]) else {
            continue;
        };
        let hints = hints
            .get_mut(index)
            .and_then(Option::take)
            .unwrap_or_default();
        if let Some(set) = writers.read_set(ir, index, &uses, &hints, &written) {
            skippable.insert(index, set);
        }
    }
    skippable
}

/// Whether every writer of the model's signals is a statement the storage walk reports.
fn model_admits(ir: &IrModel) -> bool {
    !ir.vpi_catalog
        && ir.vpi_compile_calls.is_empty()
        && ir.switch_network.is_empty()
        && ir.module_paths.is_empty()
        && ir.sdf_annotations.is_empty()
        && ir.rand_problems.is_empty()
        && ir.free_variables.is_empty()
        && ir
            .funcs
            .iter()
            .all(|function| function.dpi_export.is_none())
}

/// Who stores into one storage as the target of an assignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    Nobody,
    Process(usize),
    /// Two processes, or anything that is no process body.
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

/// The storage-walk recorder: by storage, who assigns it and whether anything else
/// stores into it.
struct Writers {
    names: SignalNames,
    /// By signal: the first signal of its C name (one storage).
    storage: Vec<usize>,
    assigned: Vec<Who>,
    other: Vec<bool>,
    /// By storage: some signal of it is a net alias member.
    aliased: Vec<bool>,
    /// By signal: a net alias view.
    views: Vec<bool>,
    /// The C names of signals stored in a fixed array's cells.
    cells: HashSet<String>,
    /// By array, as `assigned` and `other` by storage.
    array_assigned: Vec<Who>,
    array_other: Vec<bool>,
    /// By array: every assignment of it selects a constant cell.
    constant_cells: Vec<bool>,
    /// By array and constant cell, as `assigned` by storage.
    cell_assigned: HashMap<(usize, u64), Who>,
    /// By array: some dependency names its contents, so it keeps a contents marker.
    array_marked: Vec<bool>,
    /// By array: an assignment outside an `initial` procedure stores its cells.
    array_running: Vec<bool>,
    /// By process: an `initial` procedure.
    initial: Vec<bool>,
    process: Option<usize>,
    /// The net alias views the `force` or `release` statement the walk is in names as
    /// its target, one entry per store the walk reports.
    forced_views: Vec<usize>,
    /// The signal, or the array, the assignment the walk is in names as its target root.
    target: Option<usize>,
    array_target: Option<usize>,
}

impl Writers {
    fn of(ir: &IrModel, processes: &[ExecutionProcess]) -> Self {
        let names = SignalNames::new(&ir.signals);
        let storage = ir
            .signals
            .iter()
            .enumerate()
            .map(|(index, signal)| names.get(&signal.c_name).unwrap_or(index))
            .collect::<Vec<_>>();
        let cells = ir
            .arrays
            .iter()
            .filter_map(|array| array.net.as_ref())
            .flat_map(|net| net.stored.iter())
            .filter_map(|(_, cell)| ir.signals.get(*cell))
            .map(|signal| signal.c_name.clone())
            .collect();
        let mut aliased = vec![false; ir.signals.len()];
        for (signal, record) in ir.signals.iter().enumerate() {
            aliased[storage[signal]] |= !record.net_alias.is_empty();
        }
        let mut writers = Self {
            names,
            storage,
            assigned: vec![Who::Nobody; ir.signals.len()],
            other: vec![false; ir.signals.len()],
            aliased,
            views: ir
                .signals
                .iter()
                .map(|signal| !signal.net_alias.is_empty())
                .collect(),
            cells,
            array_assigned: vec![Who::Nobody; ir.arrays.len()],
            array_other: vec![false; ir.arrays.len()],
            constant_cells: vec![true; ir.arrays.len()],
            cell_assigned: HashMap::new(),
            array_marked: vec![false; ir.arrays.len()],
            array_running: vec![false; ir.arrays.len()],
            initial: ir
                .processes
                .iter()
                .map(|process| process.kind() == IrProcessKind::Initial)
                .collect(),
            process: None,
            forced_views: Vec::new(),
            target: None,
            array_target: None,
        };
        walk_storage_references(ir, Some(processes), &mut writers);
        writers
    }

    /// What a whole or packed-range hint names ([`Writers::watched`]), with the bits it
    /// names (`None`: all), when the name is current and the range lies inside it.
    fn hint(&self, ir: &IrModel, dependency: &IrDependency) -> Option<(usize, Option<(u32, u32)>)> {
        let (named, range) = match dependency {
            IrDependency::Scalar(_) | IrDependency::Real(_) => (dependency, None),
            IrDependency::PackedRange {
                storage,
                lsb,
                width,
            } => match storage.as_ref() {
                IrDependency::Scalar(_) => (storage.as_ref(), Some((*lsb, *width))),
                _ => return None,
            },
            _ => return None,
        };
        let storage = self.watched(self.names.dependency(named, &ir.signals)?);
        if let Some((lsb, width)) = range {
            let total = match ir.signals[storage].ty {
                IrType::Packed { width, .. } => width,
                IrType::Real { .. } => return None,
            };
            if width == 0 || lsb.checked_add(width).is_none_or(|end| end > total) {
                return None;
            }
        }
        Some((storage, range))
    }

    /// Whether `storage` is signal storage the runtime can watch: no net alias view and no
    /// fixed array's cell.
    fn watchable(&self, ir: &IrModel, storage: usize) -> bool {
        !self.aliased[storage] && !self.cells.contains(&ir.signals[storage].c_name)
    }

    /// What the runtime watches for a read of `signal`: a net alias view itself (its
    /// visible cell), else the signal's storage.
    fn watched(&self, signal: usize) -> usize {
        if self.views[signal] {
            signal
        } else {
            self.storage[signal]
        }
    }

    /// Whether the runtime can watch a read of `signal`, at [`Writers::watched`]:
    /// storage whose every writer is an assignment, or a packed net alias view, whose
    /// visible cell its nets publish, when nothing but a force or release stores into its
    /// own storage (the bits no net binds) and no fixed array's cell holds it.
    fn readable(&self, ir: &IrModel, signal: usize) -> bool {
        let storage = self.storage[signal];
        if !self.views[signal] {
            return !self.other[storage] && self.watchable(ir, storage);
        }
        matches!(ir.signals[signal].ty, IrType::Packed { .. })
            && !self.other[storage]
            && self.assigned[storage] == Who::Nobody
            && !self.cells.contains(&ir.signals[storage].c_name)
    }

    /// Whether the runtime can watch the contents of `array`: packed model storage whose
    /// every store is an assignment's, so each change of a cell toggles its contents
    /// marker.
    fn array_watchable(&self, ir: &IrModel, array: usize) -> bool {
        ir.arrays
            .get(array)
            .is_some_and(|record| record.is_model_storage() && !record.real && !record.is_net())
            && !self.array_other[array]
    }

    /// How a member watches `array` it reads, if it can: through the contents marker
    /// when only `initial` procedures store its cells (the marker then costs no store
    /// after those); at the cells it reads when it reads only constant cells of a dense
    /// array (`read`), whose stores then mark like any variable's; through the marker
    /// when the array keeps one anyway; else cell by cell when it is dense and has at
    /// most [`WATCHED_CELLS`] cells.
    fn array_watch(
        &self,
        ir: &IrModel,
        array: usize,
        read: Option<Vec<u64>>,
    ) -> Option<ArrayWatch> {
        if !self.array_watchable(ir, array) {
            return None;
        }
        if self.array_assigned[array] == Who::Nobody {
            return Some(ArrayWatch::Constant);
        }
        if !self.array_running[array] {
            return Some(ArrayWatch::Contents);
        }
        let record = &ir.arrays[array];
        if let Some(cells) = read.filter(|_| !record.sparse()) {
            return Some(ArrayWatch::Read(cells));
        }
        if self.array_marked[array] {
            return Some(ArrayWatch::Contents);
        }
        (!record.sparse() && record.total <= WATCHED_CELLS)
            .then_some(ArrayWatch::Cells(record.total))
    }

    /// Whether a member that assigns the cell of `array` that a write selects (`None`:
    /// no constant cell) is its only assigner, the cells of an array whose every
    /// assignment selects a constant cell being separate targets.
    fn assigns_alone(&self, array: usize, cell: Option<u64>, process: usize) -> bool {
        self.array_assigned[array] == Who::Process(process)
            || cell.is_some_and(|cell| {
                self.constant_cells[array]
                    && self.cell_assigned.get(&(array, cell)) == Some(&Who::Process(process))
            })
    }

    /// Whether the cell `cell` of `array`, whose every assignment selects a constant
    /// cell, is assigned at all after the initializers.
    fn cell_constant(&self, array: usize, cell: u64) -> bool {
        self.constant_cells[array] && !self.cell_assigned.contains_key(&(array, cell))
    }

    /// The dependency on all of `watched`, storage or a net alias view.
    fn whole(ir: &IrModel, watched: usize) -> IrDependency {
        let name = ir.dependency_name(watched);
        match ir.signals[watched].ty {
            IrType::Real { .. } => IrDependency::Real(name),
            IrType::Packed { .. } => IrDependency::Scalar(name),
        }
    }

    /// The storages and the array cells the assignments of `body` store into, when each
    /// is a plain signal or a cell of a fixed array.
    fn assigned_by(&self, ir: &IrModel, body: &[IrStmt]) -> Option<Written> {
        let mut written = Written::default();
        let mut plain = true;
        each_assignment(body, &mut |lhs| match assignment_root(lhs) {
            AssignmentRoot::Signal(signal) => written.storages.push(self.storage[signal]),
            // Else an automatic local of the body.
            AssignmentRoot::Address(address) => {
                if let Some(signal) = self.names.get(address) {
                    written.storages.push(self.storage[signal]);
                }
            }
            AssignmentRoot::Array(array, indices) => written.arrays.push((
                array,
                ir.arrays
                    .get(array)
                    .and_then(|record| record.constant_cell(indices)),
            )),
            AssignmentRoot::Other => plain = false,
        });
        written.storages.sort_unstable();
        written.storages.dedup();
        written.arrays.sort_unstable();
        written.arrays.dedup();
        plain.then_some(written)
    }

    /// The read set of member `process`: what `uses` reads (signal reads, whole or only
    /// through constant selects, then arrays), when the runtime can watch each read
    /// ([`Writers::readable`]) and `written` names only storage and arrays the member
    /// alone assigns. What is read only through constant selects is watched over the
    /// ranges `hints` give it, when they give only ranges.
    fn read_set(
        &self,
        ir: &IrModel,
        process: usize,
        uses: &Uses,
        hints: &[IrDependency],
        written: &Written,
    ) -> Option<Vec<IrDependency>> {
        let reads = &uses.reads;
        // By storage read: whether some read takes it whole, in first-read order.
        let mut order = Vec::new();
        let mut whole: HashMap<usize, bool> = HashMap::new();
        for read in reads {
            if !self.readable(ir, read.signal) {
                return None;
            }
            let storage = self.watched(read.signal);
            whole
                .entry(storage)
                .and_modify(|whole| *whole |= read.whole)
                .or_insert_with(|| {
                    order.push(storage);
                    read.whole
                });
        }
        let mut ranges: HashMap<usize, Vec<(u32, u32)>> = HashMap::new();
        for (storage, range) in hints.iter().filter_map(|hint| self.hint(ir, hint)) {
            match (range, whole.get_mut(&storage)) {
                (Some(range), Some(false)) => ranges.entry(storage).or_default().push(range),
                (None, Some(whole)) => *whole = true,
                _ => {}
            }
        }
        // By array read, in array order: the constant cells read, or `None` when some
        // read selects no constant cell.
        let mut reads_by_array: Vec<(usize, Option<Vec<u64>>)> = Vec::new();
        let mut array_reads = uses.arrays.clone();
        array_reads.sort_unstable();
        array_reads.dedup();
        for (array, cell) in array_reads {
            match reads_by_array.last_mut() {
                Some((last, cells)) if *last == array => match (cells.as_mut(), cell) {
                    (Some(cells), Some(cell)) => cells.push(cell),
                    _ => *cells = None,
                },
                _ => reads_by_array.push((array, cell.map(|cell| vec![cell]))),
            }
        }
        let watches = reads_by_array
            .into_iter()
            .map(|(array, cells)| Some((array, self.array_watch(ir, array, cells)?)))
            .collect::<Option<Vec<_>>>()?;
        if !written.arrays.iter().all(|&(array, cell)| {
            self.array_watchable(ir, array) && self.assigns_alone(array, cell, process)
        }) {
            return None;
        }
        let mut set = Vec::with_capacity(order.len() + watches.len());
        for storage in order {
            // Nothing stores into it after the initializers: it never changes. A view
            // changes with its nets.
            if self.assigned[storage] == Who::Nobody && !self.other[storage] && !self.views[storage]
            {
                continue;
            }
            match ranges.get_mut(&storage).filter(|_| !whole[&storage]) {
                Some(storage_ranges) => {
                    storage_ranges.sort_unstable();
                    storage_ranges.dedup();
                    let name = ir.dependency_name(storage);
                    set.extend(storage_ranges.iter().map(|&(lsb, width)| {
                        IrDependency::PackedRange {
                            storage: Box::new(IrDependency::Scalar(name.clone())),
                            lsb,
                            width,
                        }
                    }));
                }
                None => set.push(Self::whole(ir, storage)),
            }
        }
        for (array, watch) in watches {
            match watch {
                ArrayWatch::Constant => {}
                ArrayWatch::Contents => set.push(IrDependency::ArrayContents(array)),
                ArrayWatch::Cells(total) => {
                    set.extend((0..total).map(|index| IrDependency::ArrayElement { array, index }))
                }
                ArrayWatch::Read(cells) => set.extend(
                    cells
                        .into_iter()
                        .filter(|&index| !self.cell_constant(array, index))
                        .map(|index| IrDependency::ArrayElement { array, index }),
                ),
            }
        }
        let alone = written.storages.iter().all(|&storage| {
            !self.other[storage]
                && self.watchable(ir, storage)
                && self.assigned[storage] == Who::Process(process)
        });
        alone.then_some(set)
    }
}

/// What an assignment's target stores into.
pub(super) enum AssignmentRoot<'a> {
    Signal(usize),
    /// A cell of a fixed array, at these indices.
    Array(usize, &'a [IrExpr]),
    /// A C address: a local, or the storage a signal's name spells.
    Address(&'a str),
    Other,
}

pub(super) fn assignment_root(lhs: &IrLhs) -> AssignmentRoot<'_> {
    match lhs {
        IrLhs::Whole(signal)
        | IrLhs::Bit(signal, ..)
        | IrLhs::Part(signal, ..)
        | IrLhs::IdxPart(signal, ..) => AssignmentRoot::Signal(*signal),
        IrLhs::PackedSelect { target, .. } | IrLhs::TaggedSelect { target, .. } => {
            assignment_root(target)
        }
        IrLhs::WholeRef { addr, .. } => AssignmentRoot::Address(addr.trim_start_matches('&')),
        IrLhs::ArrayElem { arr, indices, .. } => AssignmentRoot::Array(*arr, indices),
        IrLhs::Ref { .. } | IrLhs::Stream { .. } => AssignmentRoot::Other,
    }
}

/// The signals whose stores the storage walk reports for target `lhs`
/// (`opt::passes::storage`, `collect_lhs_rw`), one per store.
fn target_signals(lhs: &IrLhs, signals: &mut Vec<usize>) {
    match lhs {
        IrLhs::Whole(signal)
        | IrLhs::Bit(signal, ..)
        | IrLhs::Part(signal, ..)
        | IrLhs::IdxPart(signal, ..) => signals.push(*signal),
        IrLhs::PackedSelect { target, .. } | IrLhs::TaggedSelect { target, .. } => {
            target_signals(target, signals)
        }
        IrLhs::Stream { parts, .. } => {
            for (part, _) in parts {
                target_signals(part, signals);
            }
        }
        IrLhs::WholeRef { .. } | IrLhs::Ref { .. } | IrLhs::ArrayElem { .. } => {}
    }
}

/// Every assignment target in `body`, nested statements included.
pub(super) fn each_assignment(body: &[IrStmt], visit: &mut impl FnMut(&IrLhs)) {
    for statement in body {
        match statement.unlocated() {
            IrStmt::Assign { lhs, .. } | IrStmt::DelayedAssign { lhs, .. } => visit(lhs),
            IrStmt::Block(body) | IrStmt::ActivationScope { body, .. } => {
                each_assignment(body, visit)
            }
            IrStmt::If { then_, els, .. } => {
                each_assignment(then_, visit);
                if let Some(els) = els {
                    each_assignment(els, visit);
                }
            }
            IrStmt::Case { items, .. } => {
                for item in items {
                    each_assignment(item.body(), visit);
                }
            }
            IrStmt::While { body, .. } | IrStmt::Repeat { body, .. } => {
                each_assignment(body, visit)
            }
            IrStmt::For {
                init, incr, body, ..
            } => {
                each_assignment(init, visit);
                each_assignment(incr, visit);
                each_assignment(body, visit);
            }
            _ => {}
        }
    }
}

impl Writers {
    /// A store into `array`, at the constant cell `cell` (`None`: none, or all).
    fn array_store(&mut self, array: usize, cell: Option<u64>) {
        let Some(other) = self.array_other.get_mut(array) else {
            return;
        };
        if self.array_target == Some(array) {
            // The assignment's own target, as in `write`.
            self.array_target = None;
            let who = self.process.map_or(Who::Many, Who::Process);
            self.array_assigned[array] = self.array_assigned[array].join(who);
            match cell {
                Some(cell) => {
                    let assigned = self
                        .cell_assigned
                        .entry((array, cell))
                        .or_insert(Who::Nobody);
                    *assigned = assigned.join(who);
                }
                None => self.constant_cells[array] = false,
            }
            if !self
                .process
                .is_some_and(|process| self.initial.get(process) == Some(&true))
            {
                self.array_running[array] = true;
            }
        } else {
            *other = true;
        }
    }
}

impl StorageRefs for Writers {
    fn names(&self) -> &SignalNames {
        &self.names
    }

    fn read(&mut self, _signal: usize) {}

    fn write(&mut self, signal: usize) {
        let Some(&storage) = self.storage.get(signal) else {
            return;
        };
        if self.target == Some(signal) {
            // The assignment's own target; any further store of the statement
            // (an output actual of a call in it) is another writer.
            self.target = None;
            let who = self.process.map_or(Who::Many, Who::Process);
            self.assigned[storage] = self.assigned[storage].join(who);
        } else if let Some(at) = self.forced_views.iter().position(|&view| view == signal) {
            // A force or release of a view forces its nets, which refresh the view
            // (`rt/scheduler/force.c`); its own storage stays as it is.
            self.forced_views.swap_remove(at);
        } else {
            self.other[storage] = true;
        }
    }

    fn statement(&mut self, statement: &IrStmt) {
        self.forced_views.clear();
        if let IrStmt::Force { lhs, .. } | IrStmt::Release { lhs } = statement {
            target_signals(lhs, &mut self.forced_views);
            let views = &self.views;
            self.forced_views
                .retain(|&signal| views.get(signal) == Some(&true));
        }
        let root = match statement {
            IrStmt::Assign { lhs, .. } | IrStmt::DelayedAssign { lhs, .. } => assignment_root(lhs),
            _ => AssignmentRoot::Other,
        };
        (self.target, self.array_target) = match root {
            AssignmentRoot::Signal(signal) => (Some(signal), None),
            AssignmentRoot::Array(array, _) => (None, Some(array)),
            AssignmentRoot::Address(_) | AssignmentRoot::Other => (None, None),
        };
    }

    fn body(&mut self, process: Option<usize>) {
        self.process = process;
        self.forced_views.clear();
        self.target = None;
        self.array_target = None;
    }

    fn sensitivity(&mut self, _process: Option<usize>) {
        self.forced_views.clear();
        self.target = None;
        self.array_target = None;
    }

    fn array_write(&mut self, array: usize) {
        self.array_store(array, None);
    }

    fn array_element_write(&mut self, array: usize, cell: Option<u64>) {
        self.array_store(array, cell);
    }

    fn dependency(&mut self, dependency: &IrDependency) {
        match dependency {
            IrDependency::ArrayContents(array) => {
                if let Some(marked) = self.array_marked.get_mut(*array) {
                    *marked = true;
                }
            }
            IrDependency::PackedRange { storage, .. } => self.dependency(storage),
            _ => {}
        }
    }

    fn array_initializer(&mut self, array: usize, before_processes: bool) {
        if !before_processes {
            if let Some(other) = self.array_other.get_mut(array) {
                *other = true;
            }
        }
    }

    fn initializer(&mut self, signal: usize, before_processes: bool) {
        // An initializer that runs before every process is no writer.
        if !before_processes {
            if let Some(&storage) = self.storage.get(signal) {
                self.other[storage] = true;
            }
        }
    }
}

/// The most cells of an array that keeps no contents marker a member watches one by one:
/// each is a reader entry of the member and a row of the cell, and each store of the
/// cell marks.
const WATCHED_CELLS: u64 = 64;

/// How a member watches an array it reads.
#[derive(Clone)]
enum ArrayWatch {
    /// Not at all: nothing stores into its cells after the initializers.
    Constant,
    /// Through the array's contents marker.
    Contents,
    /// Cell by cell, the array's cells counted.
    Cells(u64),
    /// At these cells, the only ones the member reads (ascending).
    Read(Vec<u64>),
}

/// What a member's assignments store into: signal storages and the cells of fixed
/// arrays (`None`: no constant cell).
#[derive(Default)]
struct Written {
    storages: Vec<usize>,
    arrays: Vec<(usize, Option<u64>)>,
}

/// One read of a signal by a body: `whole` unless it is the operand of a constant bit or
/// part select.
#[derive(Clone, Copy, Debug)]
pub(super) struct Read {
    pub(super) signal: usize,
    whole: bool,
}

/// What a body reads and calls.
#[derive(Default)]
pub(super) struct Uses {
    pub(super) reads: Vec<Read>,
    /// The fixed arrays it reads cells of, with the constant cell each read selects
    /// (`None`: none).
    pub(super) arrays: Vec<(usize, Option<u64>)>,
    pub(super) callees: Vec<usize>,
}

/// Whether `statements` only branch, loop, declare locals, assign and call functions,
/// with expressions that read nothing but signals, array cells, locals and constants.
/// Their reads and the functions they call are added to `uses`.
pub(super) fn statements_pure(
    arrays: &[IrArray],
    statements: &mut [IrStmt],
    uses: &mut Uses,
) -> bool {
    let mut pure = true;
    // The reads, and the operands of constant selects among them, by node address: the
    // walk visits an operand before its select.
    let mut reads = Vec::new();
    let mut selected = HashSet::new();
    walk_stmts_mut(statements, &mut |expression| {
        if !expression_pure(expression, &mut uses.callees) {
            pure = false;
        }
        match &expression.kind {
            IrExprKind::SigRead(signal) => {
                reads.push((*signal, std::ptr::from_ref::<IrExpr>(expression)));
            }
            IrExprKind::PartSel { base, .. } => {
                selected.insert(std::ptr::from_ref::<IrExpr>(base));
            }
            IrExprKind::BitSel { base, idx } if matches!(idx.kind, IrExprKind::Const(_)) => {
                selected.insert(std::ptr::from_ref::<IrExpr>(base));
            }
            IrExprKind::ArrayRead { arr, indices, .. } => {
                uses.arrays.push(array_read(arrays, *arr, indices))
            }
            _ => {}
        }
    });
    uses.reads
        .extend(reads.into_iter().map(|(signal, node)| Read {
            signal,
            whole: !selected.contains(&node),
        }));
    pure && statements
        .iter()
        .all(|statement| statement_pure(statement, &mut uses.callees))
}

/// A read of a cell of `array` at `indices`, with the constant cell it selects.
fn array_read(arrays: &[IrArray], array: usize, indices: &[IrExpr]) -> (usize, Option<u64>) {
    (
        array,
        arrays
            .get(array)
            .and_then(|record| record.constant_cell(indices)),
    )
}

fn statement_pure(statement: &IrStmt, callees: &mut Vec<usize>) -> bool {
    let all = |body: &[IrStmt], callees: &mut Vec<usize>| {
        body.iter()
            .all(|statement| statement_pure(statement, callees))
    };
    match statement.unlocated() {
        IrStmt::Nop
        | IrStmt::Label(_)
        | IrStmt::Goto(_)
        | IrStmt::Return { .. }
        | IrStmt::Assign { .. }
        | IrStmt::DelayedAssign { .. }
        | IrStmt::DeclLocal { .. } => true,
        IrStmt::Block(body) | IrStmt::ActivationScope { body, .. } => all(body, callees),
        // A `unique` or `priority` violation reports at every evaluation.
        IrStmt::If {
            then_, els, check, ..
        } => {
            check.is_none()
                && all(then_, callees)
                && els.as_deref().is_none_or(|els| all(els, callees))
        }
        IrStmt::Case { items, check, .. } => {
            check.is_none() && items.iter().all(|item| all(item.body(), callees))
        }
        IrStmt::While { body, .. } | IrStmt::Repeat { body, .. } => all(body, callees),
        IrStmt::For {
            init, incr, body, ..
        } => all(init, callees) && all(incr, callees) && all(body, callees),
        IrStmt::Call(call) => {
            if call.virtual_dispatch
                || call.virtual_call.is_some()
                || call.receiver.is_some()
                || !call.copyouts.is_empty()
                || !call.temps.is_empty()
                || !values_only(&call.args)
            {
                return false;
            }
            callees.push(call.f);
            true
        }
        _ => false,
    }
}

/// Whether one expression node reads nothing but storage, array cells, locals and
/// constants; a call adds its callee to `callees`.
fn expression_pure(expression: &IrExpr, callees: &mut Vec<usize>) -> bool {
    match &expression.kind {
        IrExprKind::Const(_)
        | IrExprKind::SigRead(_)
        | IrExprKind::LocalRead(_)
        | IrExprKind::FormalRead(_)
        | IrExprKind::Bin { .. }
        | IrExprKind::Un { .. }
        | IrExprKind::Mux { .. }
        | IrExprKind::Concat { .. }
        | IrExprKind::Replicate { .. }
        | IrExprKind::Inside { .. }
        | IrExprKind::BitSel { .. }
        | IrExprKind::PartSel { .. }
        | IrExprKind::IdxPartSel { .. }
        | IrExprKind::CastToReal { .. }
        | IrExprKind::CastToPacked { .. }
        | IrExprKind::Resize { .. }
        | IrExprKind::Convert { .. }
        | IrExprKind::BitStreamCast { .. }
        | IrExprKind::ToTwoState { .. }
        | IrExprKind::Fill(_)
        | IrExprKind::RealBin { .. }
        | IrExprKind::RealUn { .. }
        | IrExprKind::ArrayRead { .. } => true,
        IrExprKind::SysFunc(function) => matches!(
            function.as_ref(),
            IrSysFunc::Math { .. }
                | IrSysFunc::Clog2(_)
                | IrSysFunc::Bits(_)
                | IrSysFunc::BitQuery { .. }
                | IrSysFunc::Rtoi(_)
                | IrSysFunc::Itor(_)
                | IrSysFunc::RealToBits(_)
                | IrSysFunc::BitsToReal(_)
                | IrSysFunc::ShortRealToBits(_)
                | IrSysFunc::BitsToShortReal(_)
        ),
        IrExprKind::CallFn(call) => {
            if call.virtual_dispatch
                || call.virtual_call.is_some()
                || call.receiver.is_some()
                || call.void_x
                || !values_only(&call.args)
            {
                return false;
            }
            callees.push(call.f);
            true
        }
        _ => false,
    }
}

/// Whether every actual of a call is a packed or real value passed in: the callee
/// stores nothing through it.
fn values_only(args: &[IrCallArg]) -> bool {
    args.iter().all(|arg| matches!(arg, IrCallArg::Val(_)))
}

/// What each function's own body reads and calls, when it is pure in the sense of
/// [`statements_pure`] (callees aside), found once each.
pub(super) struct Functions {
    /// By function: `None` until walked; `Some(None)` when its body is impure.
    bodies: Vec<Option<Option<Uses>>>,
    /// By function: the last [`Functions::reach`] that met it.
    seen: Vec<u32>,
    epoch: u32,
}

impl Functions {
    pub(super) fn new(functions: usize) -> Self {
        Self {
            bodies: (0..functions).map(|_| None).collect(),
            seen: vec![0; functions],
            epoch: 0,
        }
    }

    /// The functions `roots` call, transitively, when every one of them is pure; walks
    /// each body once over all calls.
    pub(super) fn reach(
        &mut self,
        ir: &mut IrModel,
        names: &SignalNames,
        roots: &[usize],
    ) -> Option<Vec<usize>> {
        self.epoch = self.epoch.checked_add(1)?;
        let mut reached = Vec::new();
        let mut pending = roots.to_vec();
        while let Some(function) = pending.pop() {
            let seen = self.seen.get_mut(function)?;
            if *seen == self.epoch {
                continue;
            }
            *seen = self.epoch;
            if self.bodies[function].is_none() {
                let mut uses = Uses::default();
                let pure = function_body_pure(ir, names, function, &mut uses);
                self.bodies[function] = Some(pure.then_some(uses));
            }
            let uses = self.bodies[function].as_ref()?.as_ref()?;
            pending.extend_from_slice(&uses.callees);
            reached.push(function);
        }
        Some(reached)
    }

    /// The reads of a function [`Functions::reach`] returned.
    pub(super) fn reads(&self, function: usize) -> &[Read] {
        self.uses(function)
            .map_or(&[], |uses| uses.reads.as_slice())
    }

    /// The arrays a function [`Functions::reach`] returned reads cells of.
    pub(super) fn arrays(&self, function: usize) -> &[(usize, Option<u64>)] {
        self.uses(function)
            .map_or(&[], |uses| uses.arrays.as_slice())
    }

    fn uses(&self, function: usize) -> Option<&Uses> {
        self.bodies[function].as_ref().and_then(Option::as_ref)
    }
}

/// Whether the body of `function` itself is pure and stores only into its own automatic
/// locals (a plain function of the model with no static result, no foreign, exported,
/// method or task body); its callees are added to `callees`.
fn function_body_pure(
    ir: &mut IrModel,
    names: &SignalNames,
    function: usize,
    uses: &mut Uses,
) -> bool {
    let arrays = &ir.arrays;
    let Some(func) = ir.funcs.get_mut(function) else {
        return false;
    };
    if func.dpi.is_some()
        || func.dpi_export.is_some()
        || func.is_task
        || func.receiver_class.is_some()
        || func.virtual_slot.is_some()
        || func.return_signal.is_some()
        || !func.pre_fns.is_empty()
    {
        return false;
    }
    let mut locals = true;
    each_assignment(&func.body, &mut |lhs| {
        if !matches!(assignment_root(lhs), AssignmentRoot::Address(address) if names.get(address).is_none())
        {
            locals = false;
        }
    });
    if !locals {
        return false;
    }
    let mut pure = true;
    for local in &mut func.locals {
        if let Some(initial) = &mut local.initial {
            walk_expr_mut(initial, &mut |expression| {
                if !expression_pure(expression, &mut uses.callees) {
                    pure = false;
                }
                match expression.kind {
                    IrExprKind::SigRead(signal) => uses.reads.push(Read {
                        signal,
                        whole: true,
                    }),
                    IrExprKind::ArrayRead {
                        arr, ref indices, ..
                    } => uses.arrays.push(array_read(arrays, arr, indices)),
                    _ => {}
                }
            });
        }
    }
    pure && statements_pure(arrays, &mut func.body, uses)
}

#[cfg(test)]
mod tests;
