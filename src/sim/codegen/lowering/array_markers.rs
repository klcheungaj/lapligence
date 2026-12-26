//! Which unpacked arrays keep a contents marker, and which have waits on
//! single cells.
//!
//! A reader of a cell at a constant index waits on the cell itself, as on a
//! variable. Only a reader of the array as a whole needs a marker that every
//! cell write toggles: a wait, sensitivity, force or monitor source naming
//! [`IrDependency::ArrayContents`] (a run-time index, a whole-array read) or
//! the read set of a clock domain member that may skip its idle turns
//! (`execution/domain_skip.rs`; the cells such a set names change no settling
//! order, since it wakes no waiter), or a virtual-interface handle, which
//! reaches the marker of whatever instance's member it binds. Such an array
//! keeps it
//! ([`crate::sim::ir::IrArray::contents_marker`]); every other array has none,
//! so a write of one of its cells publishes nothing array-wide. An array
//! whose cells a dependency names ([`IrDependency::ArrayElement`]), or a
//! virtual-interface handle may, has [`crate::sim::ir::IrArray::cell_waits`]:
//! the waiters of its cells keep waking after those of other storage, as
//! they did through per-cell markers. The dependencies come from the storage
//! reference walk, which sees every dependency the model names. The decision
//! runs on the optimized execution model, just before rendering, so it sees
//! exactly the code the model runs; every rendering of a marker fails for an
//! array without one (`emit_c::model::contents_marker`).

use crate::sim::execution::ExecutionProcess;
use crate::sim::ir::{IrDependency, IrInterfaceStorage, IrModel};
use crate::sim::opt::{walk_storage_references, SignalNames, StorageRefs};

/// The arrays some dependency observes as a whole (`contents`) and those it
/// names a cell of (`cells`).
struct ArrayReaders {
    names: SignalNames,
    contents: Vec<bool>,
    cells: Vec<bool>,
}

impl StorageRefs for ArrayReaders {
    fn names(&self) -> &SignalNames {
        &self.names
    }
    fn read(&mut self, _signal: usize) {}
    fn write(&mut self, _signal: usize) {}
    fn dependency(&mut self, dependency: &IrDependency) {
        let (flags, array) = match dependency {
            IrDependency::ArrayContents(array) => (&mut self.contents, *array),
            IrDependency::ArrayElement { array, .. } => (&mut self.cells, *array),
            IrDependency::PackedRange { storage, .. } => return self.dependency(storage),
            _ => return,
        };
        if let Some(flag) = flags.get_mut(array) {
            *flag = true;
        }
    }
}

/// Set [`crate::sim::ir::IrArray::contents_marker`] and
/// [`crate::sim::ir::IrArray::cell_waits`] for every array of `model`, whose
/// process bodies are `execution` once the processes are lowered (module
/// docs), and `skips` names the read sets of the clock domain members.
pub(super) fn mark_contents_markers<'a>(
    model: &mut IrModel,
    execution: Option<&[ExecutionProcess]>,
    skips: impl IntoIterator<Item = &'a IrDependency>,
) {
    let mut readers = ArrayReaders {
        names: SignalNames::new(&model.signals),
        contents: vec![false; model.arrays.len()],
        cells: vec![false; model.arrays.len()],
    };
    walk_storage_references(model, execution, &mut readers);
    // A member's read set wakes no waiter, so the cells it watches keep their
    // settling order: only the arrays it watches as a whole need a marker.
    for dependency in skips {
        if let IrDependency::ArrayContents(array) = dependency {
            if let Some(flag) = readers.contents.get_mut(*array) {
                *flag = true;
            }
        }
    }
    for interface in &model.virtual_interfaces {
        let slots = interface
            .instances
            .iter()
            .flat_map(|instance| instance.storage.iter().flatten())
            .chain(&interface.templates);
        for storage in slots {
            if let IrInterfaceStorage::Array(array) = storage {
                for flags in [&mut readers.contents, &mut readers.cells] {
                    if let Some(flag) = flags.get_mut(*array) {
                        *flag = true;
                    }
                }
            }
        }
    }
    let flags = readers.contents.into_iter().zip(readers.cells);
    for (array, (contents, cells)) in model.arrays.iter_mut().zip(flags) {
        array.contents_marker = contents;
        array.cell_waits = cells;
    }
}

#[cfg(test)]
mod tests;
