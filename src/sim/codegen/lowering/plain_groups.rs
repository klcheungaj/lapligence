//! Net groups lowered as plain storage (plain groups, decision SB-D6).
//!
//! A `wire`, `tri`, `uwire` or `logic` net group whose every bit has exactly
//! one strong, undelayed driver resolves each bit to that driver's value, 0,
//! 1, x and z alike (IEEE 1800-2009 6.6.1, Table 6-2 with one driver), so
//! resolving it, comparing its driver slots and deferring its publication to
//! the end of the region drain compute nothing a store would not. Such a
//! group is plain ([`crate::sim::ir::IrNetGroup::plain`]): it keeps its
//! `llg_net_t`, so its resolved value, its alias views and every reader and
//! table stay as they are, but it has no driver slot, and each driver stores
//! its bits into the resolved value through the members' plain-store rule
//! (`llg_net_store`, `scheduler/combinational.c`).
//!
//! F8 (`collection/nets/plain_nets.rs`) still makes a net whose one driver
//! is one continuous assignment to the whole net a variable before any group
//! exists: a variable needs no `llg_net_t`, view refresh or range store.
//! This pass decides the groups that remain, once every body, initializer
//! and driver start is lowered, from the IR and the writers the lowering
//! noted. Whatever needs the drivers or their strengths keeps the slots
//! ([`Kept`]): a model that keeps the VPI catalog (net objects, drivers,
//! puts, forces and the net type `vpiType` shows), `--wave-deltas` or SDF,
//! which disable plain nets of every kind; a wired net type; a net delay, a
//! module path, a timing check line or a switch; a strength reader; a force
//! or release, and any other writer that is no zero-delay blocking
//! assignment of a continuous driver (a clocking drive, an initialization
//! step, a delayed or conditional driver); a driver slot that is not strong;
//! a constant driver with z bits, whose bits start z (decision T0-D4) where
//! plain bits start x; and a bit with two drivers or none. Every other
//! driven bit starts x, the output of a driver that has not evaluated yet
//! (6.7, decision T0-D3), as before.
//!
//! A write may stand in any body (a task, a fork, a class method driving a
//! clocking output through a virtual interface), so the writes come from
//! the storage reference walk (`opt::walk_storage_references`), which reports
//! every store of every signal wherever it stands; only a driver site's own
//! target writes are the driver's ([`GroupWrites`]). That walk counts every
//! member of an interface instance a virtual interface may name as written,
//! since an access through the handle names no signal, so such an
//! interface's nets keep their slots.

use std::collections::{HashMap, HashSet};

use super::net_delay_layout::{self, SiteBits};
use crate::sim::ir::{IrInitStep, IrLhs, IrModel, IrNetKind, IrStmt, IrTimingLineStorage};
use crate::sim::opt::{walk_storage_references, SignalNames, StorageRefs};

/// Why a group keeps its driver slots: the first reason found, in this
/// order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kept {
    /// The lowering keeps every group: VPI catalog, `--wave-deltas`, SDF.
    Disabled,
    /// `tri0`, `tri1`, `wand`, `wor`, `triand`, `trior` or a supply net.
    Kind,
    /// A constant or runtime-valued net delay.
    Delay,
    /// A module-path destination, a timing-check delayed line or a switch
    /// terminal, which the runtime drives or resolves itself.
    Structure,
    /// A strength reader (`%v`, a varying strength view, T1-D8).
    Strength,
    /// A force or release names the group, wherever it stands.
    Forced,
    /// A write that is no driver site's own: an initialization step, a
    /// procedural write (a clocking drive, also through a virtual
    /// interface), a system-function output inside a continuous assignment,
    /// a delayed or conditional driver, or a driver slot that two drivers
    /// write.
    Writer,
    /// A written driver slot is not (strong0, strong1).
    Weak,
    /// A write position that is no constant.
    Dynamic,
    /// One driver writes one slot through two ranges.
    Ranges,
    /// A constant driver with z bits (T0-D4).
    ConstantZ,
    /// A bit with two drivers.
    Overlap,
    /// A bit without a driver: it stays z.
    Undriven,
}

/// What the classifier gathers per group.
#[derive(Default)]
struct Drives {
    /// Each driver's written bit ranges, by driver.
    sites: Vec<Vec<(u32, u32)>>,
    /// The number of drivers that write each driver slot.
    slots: HashMap<usize, u32>,
    kept: Option<Kept>,
}

impl Drives {
    fn keep(&mut self, reason: Kept) {
        self.kept = Some(match self.kept {
            Some(kept) if (kept as u8) < (reason as u8) => kept,
            _ => reason,
        });
    }
}

/// Mark the plain groups of `model` ([`plain_group_decisions`]).
pub(super) fn mark_plain_groups(model: &mut IrModel, enabled: bool) {
    let decisions = plain_group_decisions(model, enabled);
    for (group, decision) in model.net_groups.iter_mut().zip(decisions) {
        group.plain = decision.is_ok();
    }
}

/// For every net group of `model`: plain, or why it keeps its driver slots.
/// `enabled` is whether this lowering may keep plain nets at all.
pub(super) fn plain_group_decisions(model: &IrModel, enabled: bool) -> Vec<Result<(), Kept>> {
    let count = model.net_groups.len();
    if !enabled {
        return vec![Err(Kept::Disabled); count];
    }
    let mut drives = (0..count).map(|_| Drives::default()).collect::<Vec<_>>();
    for (index, group) in model.net_groups.iter().enumerate() {
        let drive = &mut drives[index];
        if !matches!(group.kind, IrNetKind::Wire) {
            drive.keep(Kept::Kind);
        }
        if group.propagation_delay.is_some() || group.runtime_delay {
            drive.keep(Kept::Delay);
        }
        if group.strength_view.is_some() {
            drive.keep(Kept::Strength);
        }
    }
    let structural = model
        .module_paths
        .iter()
        .flat_map(|set| {
            set.destinations()
                .iter()
                .map(|destination| destination.group)
        })
        .chain(model.timing_checks.iter().flat_map(|set| {
            set.lines.iter().filter_map(|line| match line.storage {
                IrTimingLineStorage::Net { group, .. } => Some(group),
                IrTimingLineStorage::Variable => None,
            })
        }))
        .chain(model.switch_network.nodes.iter().map(|node| node.group));
    for group in structural {
        if let Some(drive) = drives.get_mut(group) {
            drive.keep(Kept::Structure);
        }
    }
    for step in &model.init_steps {
        if let IrInitStep::WriteNet { group, .. } = step {
            if let Some(drive) = drives.get_mut(*group) {
                drive.keep(Kept::Writer);
            }
        }
    }
    let mut sites = HashMap::new();
    for process in model
        .processes
        .iter()
        .filter(|process| process.continuous())
    {
        let mut walk = Walk {
            model,
            drives: &mut drives,
            sites: &mut sites,
        };
        walk.statements(process.body());
    }
    walk_storage_references(
        model,
        None,
        &mut GroupWrites {
            model,
            names: SignalNames::new(&model.signals),
            drives: &mut drives,
            sites: &sites,
            current: Current::Other,
        },
    );
    drives
        .into_iter()
        .zip(&model.net_groups)
        .map(|(drive, group)| match drive.kept {
            Some(kept) => Err(kept),
            // A slot two drivers write keeps only the last one's bits.
            None if drive.slots.values().any(|count| *count > 1) => Err(Kept::Writer),
            None => coverage(&drive.sites, group.width),
        })
        .collect()
}

/// Whether the drivers' `sites` cover every bit of a `width`-bit group once.
fn coverage(sites: &[Vec<(u32, u32)>], width: u32) -> Result<(), Kept> {
    let mut ranges = sites
        .iter()
        .flat_map(|ranges| ranges.iter().copied())
        .collect::<Vec<_>>();
    ranges.sort_unstable();
    let mut next = 0u32;
    for (low, high) in ranges {
        if low < next {
            return Err(Kept::Overlap);
        }
        if low > next {
            return Err(Kept::Undriven);
        }
        next = high.saturating_add(1);
    }
    if next < width {
        return Err(Kept::Undriven);
    }
    Ok(())
}

/// The driver sites of the continuous drivers' bodies.
struct Walk<'a> {
    model: &'a IrModel,
    drives: &'a mut [Drives],
    /// Each site, by its statement's address, with the signals its target
    /// names ([`GroupWrites`]).
    sites: &'a mut HashMap<*const IrStmt, Vec<usize>>,
}

impl Walk<'_> {
    /// The statements that run once per evaluation of a continuous driver,
    /// under no condition or loop: a zero-delay blocking assignment among
    /// them is a driver site. Any other write is found as a write that is
    /// no site's ([`GroupWrites`]).
    fn statements(&mut self, statements: &[IrStmt]) {
        for statement in statements {
            match statement.unlocated() {
                IrStmt::Block(body) => self.statements(body),
                site @ IrStmt::Assign {
                    lhs,
                    rhs,
                    nba: false,
                } => {
                    let bits = self.bits(lhs);
                    let constant_z = net_delay_layout::constant_has_z_bits(rhs);
                    self.site(lhs, bits, constant_z);
                    let mut signals = Vec::new();
                    crate::sim::ir::lhs_signals(lhs, &mut signals, &mut Vec::new());
                    self.sites.insert(std::ptr::from_ref(site), signals);
                }
                _ => {}
            }
        }
    }

    fn bits(&self, lhs: &IrLhs) -> SiteBits {
        let mut site = SiteBits::default();
        net_delay_layout::lhs_bits(self.model, lhs, &mut site);
        site
    }

    /// One driver: a zero-delay blocking assignment of a continuous driver,
    /// unconditional in its body.
    fn site(&mut self, lhs: &IrLhs, site: SiteBits, constant_z: bool) {
        for group in &site.unknown {
            if let Some(drive) = self.drives.get_mut(*group) {
                drive.keep(Kept::Dynamic);
            }
        }
        let mut slots: HashMap<usize, HashSet<usize>> = HashMap::new();
        slot_targets(self.model, lhs, &mut slots);
        for (group, mut ranges) in site.bits {
            let Some(net) = self.model.net_groups.get(group) else {
                continue;
            };
            let drive = &mut self.drives[group];
            // Bits reached through a view rather than a driver slot: the
            // emitter writes no view.
            let Some(written) = slots.get(&group) else {
                drive.keep(Kept::Writer);
                continue;
            };
            if written
                .iter()
                .any(|slot| net.driver_strengths.get(*slot) != Some(&(6, 6)))
            {
                drive.keep(Kept::Weak);
            }
            ranges.sort_unstable();
            ranges.dedup();
            // A selected write replaces its slot's previous range, so one
            // slot written through two ranges keeps only the last.
            if written.len() < ranges.len() {
                drive.keep(Kept::Ranges);
            }
            if constant_z {
                drive.keep(Kept::ConstantZ);
            }
            for slot in written {
                *drive.slots.entry(*slot).or_default() += 1;
            }
            drive.sites.push(ranges);
        }
    }
}

/// The driver slots `lhs` writes, by group: the slot of each target signal
/// that is a member of a group.
fn slot_targets(model: &IrModel, lhs: &IrLhs, out: &mut HashMap<usize, HashSet<usize>>) {
    match lhs {
        IrLhs::Whole(signal)
        | IrLhs::Bit(signal, ..)
        | IrLhs::Part(signal, ..)
        | IrLhs::IdxPart(signal, ..) => {
            if let Some((group, slot)) = model.signals.get(*signal).and_then(|s| s.net_driver) {
                out.entry(group).or_default().insert(slot);
            }
        }
        IrLhs::PackedSelect { target, .. } | IrLhs::TaggedSelect { target, .. } => {
            slot_targets(model, target, out)
        }
        IrLhs::Stream { parts, .. } => {
            for (part, _) in parts {
                slot_targets(model, part, out);
            }
        }
        IrLhs::WholeRef { .. } | IrLhs::Ref { .. } | IrLhs::ArrayElem { .. } => {}
    }
}

/// What the statement the storage walk is in makes of a write.
enum Current {
    /// A driver site: the signals its target names, each written once.
    Site(Vec<usize>),
    /// A force or release.
    Forced,
    /// Anything else.
    Other,
}

/// Every store of a group's storage that is no driver site's own keeps the
/// group: the storage reference walk reports every write of every signal,
/// in every body and table, and announces each statement before its
/// references.
struct GroupWrites<'a> {
    model: &'a IrModel,
    names: SignalNames,
    drives: &'a mut [Drives],
    sites: &'a HashMap<*const IrStmt, Vec<usize>>,
    current: Current,
}

impl GroupWrites<'_> {
    /// Keep the groups whose storage, views or net-array cells `signals`
    /// are (an alias is its canonical storage too).
    fn keep(&mut self, signals: impl IntoIterator<Item = usize>, reason: Kept) {
        let signals = signals.into_iter().flat_map(|signal| {
            let entry = self.model.signals.get(signal);
            entry.into_iter().chain(
                entry
                    .and_then(|entry| entry.alias)
                    .and_then(|alias| self.model.signals.get(alias)),
            )
        });
        for entry in signals {
            for group in entry
                .net_driver
                .map(|(group, _)| group)
                .into_iter()
                .chain(entry.net_alias.iter().map(|binding| binding.group))
            {
                if let Some(drive) = self.drives.get_mut(group) {
                    drive.keep(reason);
                }
            }
        }
    }

    /// The reason a write that is no site's own keeps its group.
    fn reason(&self) -> Kept {
        match self.current {
            Current::Forced => Kept::Forced,
            Current::Site(_) | Current::Other => Kept::Writer,
        }
    }
}

impl StorageRefs for GroupWrites<'_> {
    fn names(&self) -> &SignalNames {
        &self.names
    }

    fn read(&mut self, _signal: usize) {}

    fn write(&mut self, signal: usize) {
        if let Current::Site(expected) = &mut self.current {
            if let Some(position) = expected.iter().position(|own| *own == signal) {
                expected.swap_remove(position);
                return;
            }
        }
        self.keep([signal], self.reason());
    }

    fn statement(&mut self, statement: &IrStmt) {
        self.current = match statement {
            IrStmt::Force { .. } | IrStmt::Release { .. } => Current::Forced,
            _ => match self.sites.get(&std::ptr::from_ref(statement)) {
                Some(signals) => Current::Site(signals.clone()),
                None => Current::Other,
            },
        };
    }

    fn body(&mut self, _process: Option<usize>) {
        self.current = Current::Other;
    }

    /// The fill that starts a view (a net that is no driver slot) at z
    /// before every process starts is no writer: binding the view to its
    /// group refreshes it. Any other initializer is.
    fn initializer(&mut self, signal: usize, before_processes: bool) {
        let view = self
            .model
            .signals
            .get(signal)
            .is_some_and(|entry| entry.net_driver.is_none());
        if !(before_processes && view) {
            self.current = Current::Other;
            self.write(signal);
        }
    }

    fn array_write(&mut self, array: usize) {
        let cells = self
            .model
            .arrays
            .get(array)
            .map(|array| {
                array
                    .net_elements
                    .iter()
                    .map(|(_, signal)| *signal)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        self.keep(cells, self.reason());
    }
}

#[cfg(test)]
#[path = "plain_groups/tests.rs"]
mod tests;
