//! Sibling members: the iterations of one statement of a generate loop inside one module instance
//! (decision T1-D19).
//!
//! Two members are siblings when they belong to one module instance, come from one source
//! statement, store into the same storage (a part of it each) or each into a whole storage of its
//! own, and read the same sources. A source is a storage, or the outputs of one class as one: the
//! storage written only by members of one source statement of one instance that read the same
//! sources, whose outputs change in the passes those sources do. Sources are compared by these
//! classes, so a set's iterations wake together and a group of them evaluates no iteration whose
//! inputs a separate wake would have left alone more often than its siblings' did.
//!
//! [`coalesce`] then turns the stores of a group into one store per run of contiguous constant
//! parts of one storage, at most [`LLG_SIBLING_STORE_BITS`] bits each.

use std::collections::{HashMap, HashSet};

use super::{Read, Uses};
use crate::sim::ir::{IrExpr, IrExprKind, IrLhs, IrModel, IrStmt};
use crate::sim::semantic::Origin;

/// The widest store [`coalesce`] forms: a value of one machine word, which the emitter keeps in
/// registers and the runtime stores into a part of its target in one call.
pub const LLG_SIBLING_STORE_BITS: u32 = 64;

/// No sibling set.
const NO_SET: u32 = u32::MAX;

/// A source of a member, as sibling sets compare them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Source {
    Storage(u32),
    /// The outputs of the members of one class: one source statement and the same sources.
    Class(u32),
}

/// Where a member stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Target {
    /// Constant parts of this storage.
    Part(u32),
    /// A whole storage of its own.
    Whole,
}

/// The sibling set of each member.
pub(super) struct Siblings {
    /// By member position: its set, when the set has two members or more.
    set: Vec<u32>,
}

impl Siblings {
    /// The sibling sets of the members of `processes` at `members` (by position), with their rank,
    /// single assignment (when they have one) and its reads.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn of(
        ir: &IrModel,
        uses: &Uses,
        processes: &[super::ExecutionProcess],
        members: &[usize],
        member_of: &[Option<usize>],
        position: &[usize],
        ranks: &[u32],
        statements: &[Option<&IrStmt>],
        reads: &[Vec<Read>],
    ) -> Self {
        let count = members.len();
        // By position: the statement key (instance and origin) and the target.
        let mut keys = HashMap::<(u32, &Origin), u32>::new();
        let mut key_of = vec![NO_SET; count];
        let mut target_of = vec![None; count];
        for at in 0..count {
            let Some(statement) = statements[at] else {
                continue;
            };
            let semantic = &ir.processes[processes[members[at]].semantic_process];
            let Some(instance) = semantic.instance().filter(|_| !semantic.port_link()) else {
                continue;
            };
            if !matches!(semantic.origin(), Origin::Source { .. }) {
                continue;
            }
            let Some(target) = target(uses, statement) else {
                continue;
            };
            let next = keys.len() as u32;
            key_of[at] = *keys.entry((instance, semantic.origin())).or_insert(next);
            target_of[at] = Some(target);
        }
        // Ascending rank: a member's sources are classified once the classes of their writers,
        // whose ranks are lower, are known. A class is a statement key with the sources its
        // members read.
        let mut ascending = (0..count)
            .filter(|&at| key_of[at] != NO_SET)
            .collect::<Vec<_>>();
        ascending.sort_unstable_by_key(|&at| (ranks[at], at));
        let mut classes = HashMap::<(u32, Vec<Source>), u32>::new();
        let mut class_of = vec![NO_SET; count];
        let mut sources = vec![Vec::new(); count];
        // By storage: the one class every writer of it has, or NO_SET when a writer has none
        // (yet) or the writers have several.
        let mut writer_class = HashMap::<u32, u32>::new();
        for at in ascending {
            let mut found = reads[at]
                .iter()
                .map(|read| {
                    let class = *writer_class.entry(read.storage).or_insert_with(|| {
                        let mut found = None;
                        for &writer in uses.writer_processes(read.storage as usize) {
                            let class = member_of[writer as usize]
                                .map_or(NO_SET, |index| class_of[position[index]]);
                            match found {
                                _ if class == NO_SET => return NO_SET,
                                None => found = Some(class),
                                Some(seen) if seen != class => return NO_SET,
                                Some(_) => {}
                            }
                        }
                        found.unwrap_or(NO_SET)
                    });
                    if class == NO_SET {
                        Source::Storage(read.storage)
                    } else {
                        Source::Class(class)
                    }
                })
                .collect::<Vec<_>>();
            found.sort_unstable();
            found.dedup();
            let next = classes.len() as u32;
            class_of[at] = *classes.entry((key_of[at], found.clone())).or_insert(next);
            sources[at] = found;
        }
        // The sets: one key, the same sources and the same target, and no member reading what a
        // member of the set stores.
        let mut sets = HashMap::<(u32, &[Source], Target), Vec<usize>>::new();
        for at in 0..count {
            if let Some(target) = target_of[at] {
                sets.entry((key_of[at], &sources[at], target))
                    .or_default()
                    .push(at);
            }
        }
        let mut set = vec![NO_SET; count];
        let mut next = 0u32;
        let mut ordered = sets.into_values().collect::<Vec<_>>();
        ordered.sort_unstable_by_key(|positions| positions[0]);
        for positions in ordered {
            if positions.len() < 2 {
                continue;
            }
            let stored = positions
                .iter()
                .filter_map(|&at| statements[at].and_then(|statement| uses.stored(statement)))
                .collect::<HashSet<_>>();
            if positions
                .iter()
                .any(|&at| reads[at].iter().any(|read| stored.contains(&read.storage)))
            {
                continue;
            }
            for &at in &positions {
                set[at] = next;
            }
            next += 1;
        }
        Self { set }
    }

    /// The sibling set of the member at `at`, when it has siblings.
    pub(super) fn set(&self, at: usize) -> Option<u32> {
        let set = self.set[at];
        (set != NO_SET).then_some(set)
    }
}

/// Where assignment `statement` stores, as sibling sets compare it.
fn target(uses: &Uses, statement: &IrStmt) -> Option<Target> {
    let IrStmt::Assign { lhs, .. } = statement.unlocated() else {
        return None;
    };
    match lhs {
        IrLhs::Whole(_) => Some(Target::Whole),
        IrLhs::Bit(signal, ..) | IrLhs::Part(signal, ..) | IrLhs::IdxPart(signal, ..) => uses
            .storage
            .get(*signal)
            .map(|&storage| Target::Part(storage)),
        _ => None,
    }
}

/// A constant select index that is known and not negative.
fn known_index(index: &IrExpr) -> Option<u64> {
    let IrExprKind::Const(constant) = &index.kind else {
        return None;
    };
    let width = constant.width();
    if index.fill.is_some()
        || constant.fill().is_some()
        || constant.real_value().is_some()
        || width == 0
        || width > 64
        || constant
            .x_mask()
            .iter()
            .chain(constant.z_mask())
            .any(|word| *word != 0)
    {
        return None;
    }
    let bits = constant.bits().first().copied().unwrap_or(0) & (u64::MAX >> (64 - width));
    if constant.signed() && bits >> (width - 1) & 1 == 1 {
        return None;
    }
    Some(bits)
}

/// One blocking store of a constant part of a signal, as [`coalesce`] combines them.
struct PartStore {
    /// Index of the statement in the body.
    statement: usize,
    signal: usize,
    /// The signal's storage: the drivers of one plain net store into one.
    storage: u32,
    /// The signal's width.
    total: u32,
    lsb: u32,
    width: u32,
    two_state: bool,
}

/// The part blocking assignment `statement` stores into, when it is a constant part of a packed
/// signal whose stores take one value (a variable or a plain net), from a value of its own.
fn part_store(ir: &IrModel, uses: &Uses, statement: &IrStmt, at: usize) -> Option<PartStore> {
    let IrStmt::Assign {
        lhs,
        rhs,
        nba: false,
    } = statement.unlocated()
    else {
        return None;
    };
    if rhs.fill.is_some() {
        return None;
    }
    let (signal, lsb, width, two_state) = match lhs {
        IrLhs::Bit(signal, index, two_state) => (*signal, known_index(index)?, 1u64, *two_state),
        IrLhs::Part(signal, left, right, two_state) => {
            if right > left || *right < 0 {
                return None;
            }
            (
                *signal,
                u64::try_from(*right).ok()?,
                u64::try_from(left - right).ok()? + 1,
                *two_state,
            )
        }
        IrLhs::IdxPart(signal, base, _, width, false, two_state) => {
            (*signal, known_index(base)?, u64::from(*width), *two_state)
        }
        _ => return None,
    };
    let declared = ir.signals.get(signal)?;
    let total = u64::from(declared.ty.width());
    if width == 0 || lsb + width > total || width > u64::from(LLG_SIBLING_STORE_BITS) {
        return None;
    }
    if !declared.net_alias.is_empty()
        || declared
            .net_driver
            .is_some_and(|(group, _)| !ir.net_groups.get(group).is_some_and(|group| group.plain))
        || matches!(declared.ty, crate::sim::ir::IrType::Real { .. })
    {
        return None;
    }
    Some(PartStore {
        statement: at,
        signal,
        storage: *uses.storage.get(signal)?,
        total: u32::try_from(total).ok()?,
        lsb: u32::try_from(lsb).ok()?,
        width: u32::try_from(width).ok()?,
        two_state,
    })
}

/// `body` with each run of blocking assignments of contiguous constant parts of one storage
/// replaced by one assignment of their concatenation into the first part's signal, at most
/// [`LLG_SIBLING_STORE_BITS`] bits wide, at the place of the run's first assignment. The assignments of a group read nothing a
/// member of it stores, so none of them depends on another's store; `body` is returned as it is
/// when it holds a statement other than locals and assignments to signals.
pub(super) fn coalesce(ir: &IrModel, uses: &Uses, body: Vec<IrStmt>) -> Vec<IrStmt> {
    let mut parts = Vec::new();
    // Storage stored otherwise, through signals of other widths or in overlapping parts keeps
    // its stores in order.
    let mut kept = HashSet::new();
    let mut widths = HashMap::new();
    for (at, statement) in body.iter().enumerate() {
        if let Some(part) = part_store(ir, uses, statement, at) {
            if *widths.entry(part.storage).or_insert(part.total) != part.total {
                kept.insert(part.storage);
            }
            parts.push(part);
            continue;
        }
        match statement.unlocated() {
            IrStmt::DeclLocal { .. } => {}
            IrStmt::Assign {
                lhs:
                    IrLhs::Whole(signal)
                    | IrLhs::Bit(signal, ..)
                    | IrLhs::Part(signal, ..)
                    | IrLhs::IdxPart(signal, ..),
                ..
            } => {
                kept.extend(uses.storage.get(*signal));
            }
            _ => return body,
        }
    }
    parts.sort_unstable_by_key(|part| (part.storage, part.lsb, part.statement));
    for pair in parts.windows(2) {
        if pair[0].storage == pair[1].storage && pair[1].lsb < pair[0].lsb + pair[0].width {
            kept.insert(pair[0].storage);
        }
    }
    parts.retain(|part| !kept.contains(&part.storage));
    // By statement: the coalesced assignment that replaces it (at the run's first statement) or
    // None for one it absorbs.
    let mut replaced = HashMap::<usize, Option<IrStmt>>::new();
    let mut start = 0;
    while start < parts.len() {
        let mut end = start + 1;
        let mut width = parts[start].width;
        while end < parts.len()
            && parts[end].storage == parts[start].storage
            && parts[end].two_state == parts[start].two_state
            && parts[end].lsb == parts[end - 1].lsb + parts[end - 1].width
            && width + parts[end].width <= LLG_SIBLING_STORE_BITS
        {
            width += parts[end].width;
            end += 1;
        }
        if end - start >= 2 {
            let run = &parts[start..end];
            let values = run
                .iter()
                .rev()
                .map(|part| {
                    let IrStmt::Assign { rhs, .. } = body[part.statement].unlocated() else {
                        unreachable!("a part store is an assignment");
                    };
                    let mut value = rhs.clone();
                    if value.width != part.width || value.signed {
                        value = IrExpr::new(
                            IrExprKind::Convert { a: Box::new(value) },
                            part.width,
                            false,
                            None,
                        );
                    }
                    value
                })
                .collect::<Vec<_>>();
            let first = run.iter().map(|part| part.statement).min().unwrap_or(0);
            let lsb = run[0].lsb;
            let assign = IrStmt::Assign {
                lhs: IrLhs::Part(
                    run[0].signal,
                    i64::from(lsb + width - 1),
                    i64::from(lsb),
                    run[0].two_state,
                ),
                rhs: IrExpr::new(IrExprKind::Concat { parts: values }, width, false, None),
                nba: false,
            };
            let assign = match &body[first] {
                IrStmt::Located { origin, .. } => IrStmt::Located {
                    origin: origin.clone(),
                    statement: Box::new(assign),
                },
                _ => assign,
            };
            for part in run {
                replaced.insert(part.statement, None);
            }
            replaced.insert(first, Some(assign));
        }
        start = end;
    }
    body.into_iter()
        .enumerate()
        .filter_map(|(at, statement)| match replaced.remove(&at) {
            None => Some(statement),
            Some(coalesced) => coalesced,
        })
        .collect()
}
