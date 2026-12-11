//! Plain groups stored in their net-array cell.
//!
//! A plain group that is exactly one cell of a net array (the group of a cell
//! that a port merges bit by bit, A21-D5, or that one continuous assignment
//! drives) holds that cell's value at every moment: each bit has one strong,
//! undelayed driver and resolves to its value (IEEE 1800-2009 6.6.1). The
//! value is then kept in the cell itself. The cell's electrical signal
//! becomes the variable whose storage is the cell
//! ([`crate::sim::ir::IrNetArray::stored`]), and every other signal of the
//! group (driver slots, one-run views such as a merged formal, port sinks
//! aliasing them) becomes a storage alias of it. The group keeps no
//! `llg_net_t`, view or array alias ([`crate::sim::ir::IrNetGroup::stored_cell`]):
//! a driver stores into the cell like into a variable, and readers of the
//! cell, of the array and of the formal wait on the cell. Storage names the
//! IR holds as text are renamed to the cell. The cells of an array with a
//! sampled image keep their groups: the image lists the cells that
//! publications write.

use std::collections::{HashMap, HashSet};

use crate::sim::ir::{IrInitStep, IrModel};
use crate::sim::opt::walk_storage_names_mut;

/// The signals of one group, or `None` once a signal binds the group in a
/// way its cell cannot hold.
type Bound = Option<Vec<usize>>;

/// Store every plain group that is exactly one net-array cell in that cell
/// (module docs). Runs once every body is lowered and the plain groups are
/// marked.
pub(super) fn store_plain_cells(model: &mut IrModel) {
    let cells = stored_cells(model);
    if cells.is_empty() {
        return;
    }
    let mut renames = HashMap::new();
    let mut rewritten = HashSet::new();
    let mut removed: HashMap<usize, HashSet<u64>> = HashMap::new();
    for StoredCell {
        group,
        array,
        element,
        cell,
        signals,
    } in cells
    {
        let name = format!("{}[{element}]", model.arrays[array].c_name);
        for signal in signals {
            renames.insert(dependency_name(model, signal), name.clone());
            let entry = &mut model.signals[signal];
            entry.net_driver = None;
            entry.net_alias.clear();
            entry.alias = (signal != cell).then_some(cell);
            entry.c_name = name.clone();
            rewritten.insert(signal);
        }
        model.net_groups[group].stored_cell = Some((array, element));
        removed.entry(array).or_default().insert(element);
        model.arrays[array]
            .net
            .get_or_insert_with(Default::default)
            .stored
            .push((element, cell));
    }
    // Port sinks that alias a driver slot of a stored group alias the cell.
    for index in 0..model.signals.len() {
        let Some(target) = model.signals[index].alias else {
            continue;
        };
        if rewritten.contains(&index) || !rewritten.contains(&target) {
            continue;
        }
        let canonical = model.signals[target].alias.unwrap_or(target);
        renames.insert(
            model.signals[index].c_name.clone(),
            model.signals[canonical].c_name.clone(),
        );
        let name = model.signals[canonical].c_name.clone();
        let entry = &mut model.signals[index];
        entry.alias = Some(canonical);
        entry.c_name = name;
    }
    for (array, elements) in removed {
        let array = &mut model.arrays[array];
        array
            .net_elements
            .retain(|(element, _)| !elements.contains(element));
        if let Some(net) = &mut array.net {
            net.stored.sort_unstable_by_key(|(element, _)| *element);
        }
    }
    // A view started at z before its bind (a no-op for a view); the cell
    // starts X with its array instead (T0-D3).
    model.init_steps.retain(
        |step| !matches!(step, IrInitStep::SetScalar { sig, .. } if rewritten.contains(sig)),
    );
    walk_storage_names_mut(model, &mut |name| {
        if let Some(cell) = renames.get(name.as_str()) {
            name.clone_from(cell);
        }
    });
}

/// One group to store in its cell.
struct StoredCell {
    group: usize,
    array: usize,
    element: u64,
    /// The cell's electrical signal, which becomes the cell's variable.
    cell: usize,
    /// Every signal bound to the group, `cell` among them.
    signals: Vec<usize>,
}

/// Mark `group` as one whose cell cannot hold it.
fn reject(bound: &mut [Bound], group: usize) {
    if let Some(entry) = bound.get_mut(group) {
        *entry = None;
    }
}

/// The name a dependency on `signal` spells, as lowering wrote it
/// (`signal_dependency_name`).
fn dependency_name(model: &IrModel, signal: usize) -> String {
    let entry = &model.signals[signal];
    if entry.net_alias.is_empty() {
        entry.c_name.clone()
    } else {
        format!("llg_net_alias_{signal}.visible")
    }
}

/// The plain groups that are exactly one net-array cell, with that cell and
/// the signals bound to them, in group order.
fn stored_cells(model: &IrModel) -> Vec<StoredCell> {
    let groups = &model.net_groups;
    let mut bound: Vec<Bound> = groups
        .iter()
        .map(|group| group.plain.then(Vec::new))
        .collect();
    for (index, signal) in model.signals.iter().enumerate() {
        if let Some((group, _)) = signal.net_driver {
            match groups.get(group) {
                Some(net) if signal.ty.width() == net.width && signal.ty.signed() == net.signed => {
                    if let Some(Some(signals)) = bound.get_mut(group) {
                        signals.push(index);
                    }
                }
                _ => reject(&mut bound, group),
            }
        }
        if signal.net_alias.is_empty() {
            continue;
        }
        match signal.net_view_part() {
            Some((group, _, 0))
                if groups.get(group).is_some_and(|net| {
                    signal.ty.width() == net.width && signal.ty.signed() == net.signed
                }) =>
            {
                if let Some(Some(signals)) = bound.get_mut(group) {
                    signals.push(index);
                }
            }
            _ => {
                for binding in &signal.net_alias {
                    reject(&mut bound, binding.group);
                }
            }
        }
    }
    // By group: the one cell that publishes it, or `None` after a second.
    let mut cells: HashMap<usize, Option<(usize, u64, usize)>> = HashMap::new();
    for (array_index, array) in model.arrays.iter().enumerate() {
        for (element, signal) in &array.net_elements {
            let entry = &model.signals[*signal];
            let group = entry
                .net_driver
                .map(|(group, _)| group)
                .or_else(|| entry.net_view_part().map(|(group, _, _)| group));
            let Some(group) = group else {
                continue;
            };
            // A sampled image lists the cells a publication writes, and a
            // member's plain store into a cell publishes nothing.
            let fits = !array.real
                && !array.two_state
                && !array.sampled_image
                && array.is_model_storage()
                && groups
                    .get(group)
                    .is_some_and(|net| net.width == array.elem_width && net.signed == array.signed);
            cells
                .entry(group)
                .and_modify(|cell| *cell = None)
                .or_insert(fits.then_some((array_index, *element, *signal)));
        }
    }
    let mut stored = Vec::new();
    for (group, signals) in bound.into_iter().enumerate() {
        let (Some(signals), Some(Some((array, element, cell)))) =
            (signals, cells.get(&group).copied())
        else {
            continue;
        };
        // Each signal reads the cell as its own storage, so all have its type.
        let ty = model.signals[cell].ty;
        if !signals.contains(&cell)
            || model.arrays[array].signed != ty.signed()
            || signals.iter().any(|signal| model.signals[*signal].ty != ty)
        {
            continue;
        }
        stored.push(StoredCell {
            group,
            array,
            element,
            cell,
            signals,
        });
    }
    stored
}

#[cfg(test)]
#[path = "cells/tests.rs"]
mod tests;
