//! Static nonblocking shadows of single-writer variables (F2).
//!
//! A queued nonblocking update costs a heap record per executed assignment:
//! allocated at issue, committed and freed in the NBA region. A variable
//! whose every write is an untimed nonblocking assignment of one module
//! `always` procedure instead keeps one static shadow (the runtime's
//! `llg_nba_shadow_t`): each update applies to the shadow's value, and the
//! NBA region writes that value to the variable once, at the position of
//! the batch's first update of it among the queued updates (`nba_commit.c`).
//! The variable is so first written where its first record would have been,
//! with the value its last record would have left, so the change records
//! open and the T1-D11 check settles them in the same order: waiters,
//! VPI value-change callbacks, assertion clocks and clocking history see the
//! same changes in the same order (`docs/lrm_decisions.md`). What the
//! variable no longer takes is an intermediate value of the batch, which
//! only a consumer of each write sees; those are excluded, as for the merge
//! of overridden updates (`nba_merge.rs`).
//!
//! A variable gets a shadow when all of these hold:
//!
//! - It is a packed variable, through every name of its storage
//!   (`nba_merge::plain_variable`), and the model has no consumer of each
//!   write of it or of any storage (`nba_merge::observed_storage`, without
//!   value-only sampled registrations, which act only at the start of a time
//!   step), and no VPI catalog: an application may then write, delay-write
//!   or force any variable.
//! - Every write the storage walk reports
//!   (`opt::walk_storage_references`) is a shadow site: an untimed
//!   nonblocking assignment of the whole variable, a constant or run-time
//!   bit or part of it, or a packed member chain of it, in the body of an
//!   `always` or `always_ff` procedure of a module (no program, checker,
//!   continuous driver or callback host), outside the brackets that bind,
//!   hold or locate updates. A declaration initializer applied before every
//!   process starts writes nothing a shadow holds; any other write, an
//!   address that can store into the variable, and sites in two processes
//!   keep the queued records.
//!
//! The single writer makes a selected update exact: the first one of a batch
//! copies the variable into the shadow, and nothing else changes the variable
//! before the commit.

use super::nba_merge::{observed_storage, plain_variable, MonitorReads};
use crate::sim::ir::{IrContainerStmt, IrLhs, IrModel, IrProcess, IrProcessKind, IrStmt};
use crate::sim::opt::{walk_storage_references, SignalNames, StorageRefs};

/// Decide which variables of `model` keep a static nonblocking shadow and
/// record it in [`IrModel::nba_shadows`] (module docs). Returns how many
/// storages (distinct C names) got one.
pub(in crate::sim::codegen) fn assign_nba_shadows(
    model: &mut IrModel,
    monitors: &MonitorReads,
) -> usize {
    model.nba_shadows.clear();
    if model.vpi_catalog {
        return 0;
    }
    let Some(observed) = observed_storage(model, monitors, false) else {
        return 0;
    };
    let mut writers = Writers {
        names: SignalNames::new(&model.signals),
        writers: vec![Writer::None; model.signals.len()],
        eligible: model.processes.iter().map(eligible_process).collect(),
        process: None,
        brackets: Brackets::default(),
    };
    walk_storage_references(model, None, &mut writers);
    // Every signal naming one storage shares its C name; the storage keeps a
    // shadow only when the writes through all of its names qualify.
    let mut storages: std::collections::HashMap<&str, Writer> = std::collections::HashMap::new();
    for (index, signal) in model.signals.iter().enumerate() {
        let writer = if plain_variable(&model.signals, index) {
            writers.writers[index]
        } else {
            Writer::Many
        };
        storages
            .entry(signal.c_name.as_str())
            .and_modify(|joined| *joined = joined.join(writer))
            .or_insert(writer);
    }
    let shadows = model
        .signals
        .iter()
        .map(|signal| {
            matches!(
                storages.get(signal.c_name.as_str()),
                Some(Writer::Process(_))
            ) && !observed.contains(&signal.c_name)
        })
        .collect::<Vec<_>>();
    let count = storages
        .iter()
        .filter(|(name, writer)| matches!(writer, Writer::Process(_)) && !observed.contains(**name))
        .count();
    model.nba_shadows = shadows;
    count
}

/// Whether the untimed nonblocking assignments of `process` may update
/// shadows: an `always` or `always_ff` procedure of a module, which runs in
/// the Active region set.
fn eligible_process(process: &IrProcess) -> bool {
    matches!(
        process.kind,
        IrProcessKind::Always | IrProcessKind::FlipFlop
    ) && process.program.is_none()
        && !process.checker
        && !process.callback_host
        && process.continuous.is_none()
}

/// The signal a shadow site writes: the whole signal, a bit or part of it,
/// or a packed member chain of the whole signal.
fn site_root(lhs: &IrLhs) -> Option<usize> {
    match lhs {
        IrLhs::Whole(signal)
        | IrLhs::Bit(signal, ..)
        | IrLhs::Part(signal, ..)
        | IrLhs::IdxPart(signal, ..) => Some(*signal),
        IrLhs::PackedSelect { target, .. } => match target.as_ref() {
            IrLhs::Whole(signal) => Some(*signal),
            _ => None,
        },
        IrLhs::TaggedSelect { .. }
        | IrLhs::WholeRef { .. }
        | IrLhs::Ref { .. }
        | IrLhs::ArrayElem { .. }
        | IrLhs::Stream { .. } => None,
    }
}

/// Who writes a signal: nothing yet, shadow sites of one process, or
/// anything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Writer {
    None,
    Process(usize),
    Many,
}

impl Writer {
    fn join(self, other: Writer) -> Writer {
        match (self, other) {
            (Writer::None, writer) | (writer, Writer::None) => writer,
            (Writer::Process(a), Writer::Process(b)) if a == b => self,
            _ => Writer::Many,
        }
    }
}

/// The update brackets open where the walk is.
#[derive(Default)]
struct Brackets {
    bound: bool,
    held: bool,
    located: bool,
}

impl Brackets {
    fn note(&mut self, statement: &IrStmt) {
        let IrStmt::Container(operation) = statement else {
            return;
        };
        match operation.as_ref() {
            IrContainerStmt::NbaBindOpen => self.bound = true,
            IrContainerStmt::NbaBindClose => self.bound = false,
            IrContainerStmt::NbaHoldOpen(_) => self.held = true,
            IrContainerStmt::NbaHoldClose => self.held = false,
            IrContainerStmt::NbaLocate { .. } => self.located = true,
            IrContainerStmt::NbaLocateEnd => self.located = false,
            _ => {}
        }
    }

    fn any(&self) -> bool {
        self.bound || self.held || self.located
    }
}

/// The storage-walk recorder: the writer of each signal.
struct Writers {
    names: SignalNames,
    writers: Vec<Writer>,
    /// By process index: [`eligible_process`].
    eligible: Vec<bool>,
    /// The process whose body the walk is in.
    process: Option<usize>,
    brackets: Brackets,
}

impl StorageRefs for Writers {
    fn names(&self) -> &SignalNames {
        &self.names
    }

    fn read(&mut self, _signal: usize) {}

    fn write(&mut self, signal: usize) {
        if let Some(writer) = self.writers.get_mut(signal) {
            *writer = Writer::Many;
        }
    }

    fn statement(&mut self, statement: &IrStmt) {
        self.brackets.note(statement);
    }

    fn shadow_update(&mut self, statement: &IrStmt) -> bool {
        let Some(process) = self.process.filter(|process| self.eligible[*process]) else {
            return false;
        };
        let IrStmt::Assign { lhs, nba: true, .. } = statement else {
            return false;
        };
        if self.brackets.any() {
            return false;
        }
        let Some(writer) = site_root(lhs).and_then(|signal| self.writers.get_mut(signal)) else {
            return false;
        };
        *writer = writer.join(Writer::Process(process));
        true
    }

    fn body(&mut self, process: Option<usize>) {
        self.process = process;
        self.brackets = Brackets::default();
    }

    fn initializer(&mut self, signal: usize, before_processes: bool) {
        if !before_processes {
            self.write(signal);
        }
    }
}

#[cfg(test)]
mod tests;
