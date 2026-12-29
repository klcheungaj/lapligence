//! The dependencies of a combinational member that its optimized evaluation reads.
//!
//! Lowering takes a member's dependency list from what its source names, the operands of
//! a conditional whose condition is a constant included; the optimizer then folds such a
//! conditional to the branch it takes, so the member waits on storage its evaluation never
//! reads. A member evaluates at time 0 and then whenever a dependency changes, and an
//! evaluation that reads none of the changed storage stores the values its outputs hold:
//! the member computes its stores from what it reads (decision T1-D15). So a member drops
//! a signal or array dependency its evaluation does not read when that evaluation:
//!
//! - evaluates first: a continuous driver, `always_comb` or `always_latch` (an `always @*`
//!   procedure waits first, and its first evaluation follows a change of any dependency);
//! - is pure in the sense of `domain_skip::statements_pure`: it branches, loops, declares
//!   locals, assigns and calls functions that store only their own locals, and its
//!   expressions read nothing but signals, array cells, locals and constants (no `unique`
//!   or `priority` check, no statement coverage counter, no system call with a state);
//! - reads no signal it stores into before it stores the whole signal, and no array it
//!   stores into, so that it carries nothing from one evaluation to the next: a signal it
//!   reads after storing it is one its leading blocking assignments store whole (the
//!   default assignment of an `always_comb`) before anything reads it.
//!
//! Any other dependency stays, and so does every dependency of any other member or
//! process: their wakes are what the text gives them.

use std::collections::HashSet;

use super::domain_skip::{assignment_root, each_assignment, statements_pure, AssignmentRoot};
use super::domain_skip::{Functions, Uses};
use super::{CombinationalOrder, ExecutionProcess, ExecutionTerminator, TriggerPlan};
use crate::sim::ir::{IrArray, IrDependency, IrLhs, IrModel, IrShape, IrStmt};
use crate::sim::opt::SignalNames;

/// Drop from the dependency list of every qualifying member of `combinational` the
/// signals and arrays its evaluation does not read (module docs), from the execution
/// trigger and the lowered shape alike.
pub(super) fn prune(
    ir: &mut IrModel,
    processes: &mut [ExecutionProcess],
    combinational: &CombinationalOrder,
) {
    if combinational.members() == 0 {
        return;
    }
    let names = SignalNames::new(&ir.signals);
    let storage = ir
        .signals
        .iter()
        .enumerate()
        .map(|(index, signal)| names.get(&signal.c_name).unwrap_or(index))
        .collect::<Vec<_>>();
    let mut functions = Functions::new(ir.funcs.len());
    for process in processes.iter_mut() {
        if combinational.rank(process) == 0 {
            continue;
        }
        let semantic = process.semantic_process;
        // An evaluate-first member is one block that ends waiting on its list.
        let [block] = process.blocks.as_mut_slice() else {
            continue;
        };
        let ExecutionTerminator::Suspend {
            trigger: TriggerPlan::Signals(reads),
            ..
        } = &mut block.terminator
        else {
            continue;
        };
        let mut uses = Uses::default();
        if !statements_pure(&ir.arrays, &mut block.operations, &mut uses) {
            continue;
        }
        let Some(called) = functions.reach(ir, &names, &uses.callees) else {
            continue;
        };
        let mut read = uses
            .reads
            .iter()
            .map(|read| storage[read.signal])
            .collect::<HashSet<_>>();
        let mut read_arrays = uses
            .arrays
            .iter()
            .map(|(array, _)| *array)
            .collect::<HashSet<_>>();
        for function in called {
            read.extend(functions.reads(function).iter().map(|r| storage[r.signal]));
            read_arrays.extend(functions.arrays(function).iter().map(|(array, _)| *array));
        }
        let mut defined = HashSet::new();
        defined_first(
            &ir.arrays,
            &mut block.operations,
            &storage,
            &mut HashSet::new(),
            &mut defined,
        );
        let carried_in = |signal: usize| {
            let signal = storage[signal];
            read.contains(&signal) && !defined.contains(&signal)
        };
        let mut carried = false;
        each_assignment(&block.operations, &mut |lhs| match assignment_root(lhs) {
            AssignmentRoot::Signal(signal) => carried |= carried_in(signal),
            AssignmentRoot::Array(array, _) => carried |= read_arrays.contains(&array),
            // A local of the evaluation, or a signal by its C name.
            AssignmentRoot::Address(address) => {
                carried |= names.get(address).is_some_and(carried_in);
            }
            AssignmentRoot::Other => carried = true,
        });
        if carried {
            continue;
        }
        let needed =
            |dependency: &IrDependency| read_by(dependency, &names, &storage, &read, &read_arrays);
        if reads.iter().all(needed) {
            continue;
        }
        reads.retain(needed);
        if let Some(IrShape::SensLoop { reads }) = ir
            .processes
            .get_mut(semantic)
            .map(|process| &mut process.shape)
        {
            reads.retain(needed);
        }
    }
}

/// Add to `defined` the storages `body` stores whole before anything reads them: the
/// targets of its leading blocking assignments of whole signals, each with a value that
/// calls nothing, when neither that value nor an assignment before it reads the target.
/// `read` collects the storages those values read. Returns whether every statement of
/// `body` was such an assignment.
fn defined_first(
    arrays: &[IrArray],
    body: &mut [IrStmt],
    storage: &[usize],
    read: &mut HashSet<usize>,
    defined: &mut HashSet<usize>,
) -> bool {
    for statement in body.iter_mut() {
        if let IrStmt::Block(inner) = statement.unlocated_mut() {
            if !defined_first(arrays, inner, storage, read, defined) {
                return false;
            }
            continue;
        }
        let IrStmt::Assign {
            lhs: IrLhs::Whole(signal),
            nba: false,
            ..
        } = statement.unlocated()
        else {
            return false;
        };
        let target = storage[*signal];
        let mut uses = Uses::default();
        if !statements_pure(arrays, std::slice::from_mut(statement), &mut uses)
            || !uses.callees.is_empty()
        {
            return false;
        }
        read.extend(uses.reads.iter().map(|read| storage[read.signal]));
        if !read.contains(&target) {
            defined.insert(target);
        }
    }
    true
}

/// Whether the evaluation reads what `dependency` names: any bit of a signal, any cell
/// of an array. Other kinds stay.
fn read_by(
    dependency: &IrDependency,
    names: &SignalNames,
    storage: &[usize],
    read: &HashSet<usize>,
    read_arrays: &HashSet<usize>,
) -> bool {
    match dependency {
        IrDependency::PackedRange { storage: whole, .. } => {
            read_by(whole, names, storage, read, read_arrays)
        }
        IrDependency::Scalar(name) | IrDependency::Real(name) => names
            .get(name)
            .is_none_or(|signal| read.contains(&storage[signal])),
        IrDependency::ArrayContents(array) | IrDependency::ArrayElement { array, .. } => {
            read_arrays.contains(array)
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests;
