//! Static nonblocking shadows of single-writer variables and array cells.
//!
//! A queued nonblocking update costs a heap record per executed assignment. A packed
//! variable whose every write is an untimed nonblocking assignment in one module
//! `always` or `always_ff` procedure keeps one static shadow (`llg_nba_shadow_t`)
//! instead: updates apply to the shadow, and the NBA region writes it once, at the
//! position of the batch's first update that changes it (one that leaves it as it is
//! is no update event), so the T1-D11 check settles its changes in the order queued
//! records give. The single writer makes a selected update exact: the batch's first
//! changing update copies the variable, which nothing else changes before the commit.
//! Excluded are variables a consumer of each write sees (`nba_merge::observed_storage`,
//! as in `nba_merge.rs`) and models with a VPI catalog, whose applications may write or
//! force any variable. Unpacked arrays of at most
//! [`LLG_NBA_ELEMENT_SHADOW_MAX_CELLS`] packed cells get one shadow per cell by the same
//! rules; the table costs 48 bytes per cell, which a memory written a few cells per
//! clock does not repay. An unknown or out-of-range index writes nothing.
//!
//! An array that several processes write, each a different cell, is a set of
//! variables: when every write of a dense array selects a constant cell (none is
//! whole-array, at a run-time index or outside an assignment's target), each cell
//! whose every write is such an update of one procedure keeps a shadow of its own
//! ([`IrElementShadows::Cells`]), and the table holds only those cells, at entries
//! generation finds from the constant index. A generate loop whose iterations each
//! update one stage of a shared array is the common case.

use std::collections::HashMap;

use super::nba_merge::{observed_storage, plain_variable, MonitorReads};
use crate::sim::ir::{
    IrArray, IrContainerStmt, IrElementShadows, IrLhs, IrModel, IrProcess, IrProcessKind, IrStmt,
    LLG_NBA_ELEMENT_SHADOW_MAX_CELLS,
};
use crate::sim::opt::{walk_storage_references, SignalNames, StorageRefs};

/// Decide which variables of `model` keep a static nonblocking shadow and
/// which arrays a table of them, and record it in [`IrModel::nba_shadows`]
/// and [`IrModel::nba_element_shadows`] (module docs). Returns how many
/// variable storages (distinct C names) got one.
pub(in crate::sim::codegen) fn assign_nba_shadows(
    model: &mut IrModel,
    monitors: &MonitorReads,
) -> usize {
    model.nba_shadows.clear();
    model.nba_element_shadows.clear();
    if model.vpi_catalog {
        return 0;
    }
    let Some(observed) = observed_storage(model, monitors) else {
        return 0;
    };
    let mut writers = Writers {
        names: SignalNames::new(&model.signals),
        arrays: &model.arrays,
        writers: vec![Writer::None; model.signals.len()],
        array_writers: vec![Writer::None; model.arrays.len()],
        constant_cells: vec![true; model.arrays.len()],
        cell_writers: HashMap::new(),
        eligible: model.processes.iter().map(eligible_process).collect(),
        process: None,
        brackets: Brackets::default(),
    };
    walk_storage_references(model, None, &mut writers);
    let Writers {
        writers: signal_writers,
        array_writers,
        constant_cells,
        cell_writers,
        ..
    } = writers;
    // Every signal naming one storage shares its C name; the storage keeps a
    // shadow only when the writes through all of its names qualify.
    let mut storages: std::collections::HashMap<&str, Writer> = std::collections::HashMap::new();
    for (index, signal) in model.signals.iter().enumerate() {
        let writer = if plain_variable(&model.signals, index) {
            signal_writers[index]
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
    // By array, the cells one procedure updates alone, ascending.
    let mut single_cells: HashMap<usize, Vec<u64>> = HashMap::new();
    for ((array, cell), writer) in cell_writers {
        if matches!(writer, Writer::Process(_)) && constant_cells[array] {
            single_cells.entry(array).or_default().push(cell);
        }
    }
    let element_shadows = model
        .arrays
        .iter()
        .enumerate()
        .map(|(index, array)| {
            if observed.contains(&array.c_name) {
                IrElementShadows::None
            } else if matches!(array_writers[index], Writer::Process(_))
                && element_shadow_storage(array)
            {
                IrElementShadows::All
            } else if cell_shadow_storage(array) {
                match single_cells.remove(&index) {
                    Some(mut cells) => {
                        cells.sort_unstable();
                        IrElementShadows::Cells(cells)
                    }
                    None => IrElementShadows::None,
                }
            } else {
                IrElementShadows::None
            }
        })
        .collect();
    model.nba_shadows = shadows;
    model.nba_element_shadows = element_shadows;
    count
}

/// Whether `array` is storage whose cells can keep a table of shadows:
/// dense packed variable cells of the model, at most
/// [`LLG_NBA_ELEMENT_SHADOW_MAX_CELLS`] of them.
fn element_shadow_storage(array: &IrArray) -> bool {
    cell_shadow_storage(array) && array.total <= LLG_NBA_ELEMENT_SHADOW_MAX_CELLS
}

/// Whether the cells of `array` can keep shadows at all: dense packed
/// variable cells of the model, each a value at a fixed address.
fn cell_shadow_storage(array: &IrArray) -> bool {
    array.is_model_storage()
        && !array.is_net()
        && !array.real
        && !array.descriptor
        && !array.sparse()
        && array.elem_width > 0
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

/// What a shadow site writes.
enum SiteRoot {
    Signal(usize),
    /// A cell of the array, with any element select.
    Array(usize),
}

/// The storage a shadow site writes: the whole signal, a bit or part of it,
/// a packed member chain of the whole signal, or an element of an array.
fn site_root(lhs: &IrLhs) -> Option<SiteRoot> {
    if let IrLhs::ArrayElem { arr, .. } = lhs {
        return Some(SiteRoot::Array(*arr));
    }
    signal_site_root(lhs).map(SiteRoot::Signal)
}

/// The signal of a variable shadow site (see [`site_root`]).
fn signal_site_root(lhs: &IrLhs) -> Option<usize> {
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

/// The storage-walk recorder: the writer of each signal, array and constant
/// cell.
struct Writers<'a> {
    names: SignalNames,
    arrays: &'a [IrArray],
    writers: Vec<Writer>,
    array_writers: Vec<Writer>,
    /// By array: every write so far selects a constant cell.
    constant_cells: Vec<bool>,
    /// By array and constant cell: who writes the cell.
    cell_writers: HashMap<(usize, u64), Writer>,
    /// By process index: [`eligible_process`].
    eligible: Vec<bool>,
    /// The process whose body the walk is in.
    process: Option<usize>,
    brackets: Brackets,
}

impl Writers<'_> {
    /// Record `writer` for the cell of `array` that a write selects (`None`:
    /// no constant cell, which makes every cell's writer unknown).
    fn cell_write(&mut self, array: usize, cell: Option<u64>, writer: Writer) {
        match cell {
            Some(cell) => {
                let joined = self
                    .cell_writers
                    .entry((array, cell))
                    .or_insert(Writer::None);
                *joined = joined.join(writer);
            }
            None => {
                if let Some(constant) = self.constant_cells.get_mut(array) {
                    *constant = false;
                }
            }
        }
    }
}

impl StorageRefs for Writers<'_> {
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
        let writer = match site_root(lhs) {
            Some(SiteRoot::Signal(signal)) => self.writers.get_mut(signal),
            Some(SiteRoot::Array(array)) => {
                let cell = match lhs {
                    IrLhs::ArrayElem { indices, .. } => self
                        .arrays
                        .get(array)
                        .and_then(|record| record.constant_cell(indices)),
                    _ => None,
                };
                self.cell_write(array, cell, Writer::Process(process));
                self.array_writers.get_mut(array)
            }
            None => None,
        };
        let Some(writer) = writer else {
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

    fn array_write(&mut self, array: usize) {
        self.cell_write(array, None, Writer::Many);
        if let Some(writer) = self.array_writers.get_mut(array) {
            *writer = Writer::Many;
        }
    }

    fn array_element_write(&mut self, array: usize, cell: Option<u64>) {
        self.cell_write(array, cell, Writer::Many);
        if let Some(writer) = self.array_writers.get_mut(array) {
            *writer = Writer::Many;
        }
    }
}

#[cfg(test)]
mod tests;
