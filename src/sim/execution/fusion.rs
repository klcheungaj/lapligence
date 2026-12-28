//! Groups of combinational members evaluated as one.
//!
//! An intermediate is a member whose one output, written by it alone, only members of its own
//! module instance read, and nothing else that could observe it: no other process, subroutine,
//! assertion, coverage monitor, force, runtime consumer, VPI catalog or waveform. It joins the
//! group of its readers when they all belong to one, so a group is a root member and the
//! intermediates whose values flow only into it, at most [`LLG_FUSE_GROUP_MEMBERS`] members of
//! one instance body. Every member of a group is one blocking assignment from an expression
//! that only computes a value, outside every loop of the logic, and starts at time zero.
//!
//! The root's evaluation computes the group: each intermediate's value in dependency order (an
//! intermediate read once inline at the read, one read more often into a local) and then the
//! root's assignment with those values in place of the intermediates' outputs. Only the root
//! stores. The runtime (`llg_comb_fuse`, scheduler/combinational.c) evaluates every member alone
//! until the first Active queue of the run has emptied, so time zero is that of the members;
//! from then on what an intermediate read marks the root, which takes the root's rank and is
//! queued where the write that changed its input wakes it (decision T1-D15), and an
//! intermediate's output keeps the value of its last evaluation alone. A root evaluated where an
//! intermediate's value would not have changed stores what the root already holds.
//!
//! Sibling roots, the iterations of one statement of a generate loop inside one module instance
//! (`siblings.rs`, decision T1-D19), share one group of at most [`LLG_SIBLING_GROUP_MEMBERS`]
//! members, and an intermediate of such a statement whose readers belong to several groups of its
//! instance merges them. The group's evaluation computes its intermediates, then every root's
//! assignment, each run of contiguous constant parts of one storage as one store; its
//! representative root, the first of the highest rank, is the group's root at run time. Every
//! root keeps its target, so only intermediates lose storage.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

mod siblings;

use super::{CombinationalOrder, ExecutionProcess};
use crate::sim::ir::{IrExpr, IrExprKind, IrLhs, IrModel, IrStmt};
use crate::sim::opt::{
    walk_expr_mut, walk_stmts_mut, walk_storage_references, SignalNames, StorageRefs,
};

/// The most members one group holds, its root included. A change of any input of a group
/// evaluates every member's expression, where alone only the members on the changed input's
/// path were evaluated: the bound keeps that extra work, and the size of the root's function,
/// to a few member evaluations, each of which costs about what one member's scheduling does.
/// A group that reaches it leaves the next intermediate to start a group of its own, so the
/// grouping, and with it the order the groups are queued in, follows the bound.
pub const LLG_FUSE_GROUP_MEMBERS: usize = 16;

/// The most members a group of sibling roots holds, intermediates included. A change of any input
/// of the group evaluates all of them: the bound keeps the root's function, which is shared by the
/// instances, to a size a C compiler builds in linear time, and leaves a longer generate loop to
/// several groups of consecutive iterations.
pub const LLG_SIBLING_GROUP_MEMBERS: usize = 256;

/// The groups of a model's members and the evaluation each root takes.
#[derive(Clone, Debug, Default)]
pub struct MemberFusion {
    /// By absorbed member (index in the lowered processes): its group's root.
    absorbed: HashMap<usize, usize>,
    /// By root (index in the lowered processes): its fused evaluation.
    fused: HashMap<usize, Vec<IrStmt>>,
}

impl MemberFusion {
    /// The groups of `processes`, the lowered processes of `ir` with their members `order`.
    pub fn of(ir: &IrModel, processes: &[ExecutionProcess], order: &CombinationalOrder) -> Self {
        analyze(ir, processes, order).0
    }

    /// The root (by index in `processes`) of the group `process` is absorbed into, if any.
    pub fn root_of(&self, process: usize) -> Option<usize> {
        self.absorbed.get(&process).copied()
    }

    /// The evaluation of root `process` once its group is fused.
    pub fn fused_body(&self, process: usize) -> Option<&[IrStmt]> {
        self.fused.get(&process).map(Vec::as_slice)
    }

    /// How many members are absorbed into a group.
    pub fn absorbed(&self) -> usize {
        self.absorbed.len()
    }

    /// What the analysis of `of` finds for each member of `processes`, in process order.
    pub fn census(
        ir: &IrModel,
        processes: &[ExecutionProcess],
        order: &CombinationalOrder,
    ) -> Vec<MemberCensus> {
        analyze(ir, processes, order).1
    }
}

/// What the analysis found for one member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberCensus {
    /// The member, by index in the lowered processes.
    pub process: usize,
    /// Its one output is read by members of the member's instance only, and by nothing else.
    pub internal: bool,
    /// The members reading its output, when `internal`.
    pub readers: Vec<usize>,
    /// Whether it is absorbed, a group's root, or neither and why.
    pub outcome: Outcome,
}

/// Whether a member is absorbed into a group, the root of one, or neither and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Absorbed { root: usize },
    Root,
    Kept(Kept),
}

/// Why a member is not absorbed, in the order the analysis tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kept {
    /// The model has the VPI catalog or waveform support.
    ModelObserved,
    /// A port connection, or a process of no module instance.
    NoInstance,
    /// It stores into an array, or into no storage.
    NoSignalOutput,
    /// Another process or an initializer stores into an output too.
    SharedOutput,
    /// A process that is no member, a subroutine, an assertion, a monitor or
    /// another consumer outside the members reads an output, or an output is a
    /// net-array cell, which readers also reach through its array.
    Observed,
    /// An output is a net with alias views, a real or packed storage no
    /// member function owns as one value.
    OutputStorage,
    /// A member of another instance, or a port connection, reads an output.
    OtherInstance,
    /// Nothing reads its output.
    Unread,
    /// The member shares a loop of the logic with another member.
    Loop,
    /// It stores into more than one storage.
    SeveralOutputs,
    /// It is not spawned at startup.
    NoStart,
    /// It is not one blocking assignment of a whole output from an expression
    /// that computes a value and nothing else, or it waits before it evaluates.
    Shape,
    /// A reader is not such an assignment (of any target), so it roots no group.
    ReaderShape,
    /// A reader does not rank above it, so the ranks give no order to compute them in.
    ReaderRank,
    /// Its readers belong to different groups.
    ReaderGroups,
    /// A reader reads part of the output, or with another type.
    PartialRead,
    /// Its readers' group holds `LLG_FUSE_GROUP_MEMBERS` members (`LLG_SIBLING_GROUP_MEMBERS` for a
    /// group of sibling roots).
    GroupFull,
    /// It reads what a root of its readers' group stores.
    GroupStores,
}

/// No group, in the analysis's tables by member position.
const NONE: usize = usize::MAX;

/// The storage a member's assignment reads: how often, and whether every read is a whole read
/// of the storage's type.
#[derive(Clone, Copy)]
struct Read {
    storage: u32,
    count: u32,
    whole: bool,
}

fn analyze(
    ir: &IrModel,
    processes: &[ExecutionProcess],
    order: &CombinationalOrder,
) -> (MemberFusion, Vec<MemberCensus>) {
    let members = processes
        .iter()
        .enumerate()
        .filter(|(_, process)| order.rank(process) != 0)
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let mut fusion = MemberFusion::default();
    if members.is_empty() {
        return (fusion, Vec::new());
    }
    if ir.vpi_catalog || ir.waveform {
        let census = members
            .iter()
            .map(|&process| MemberCensus {
                process,
                internal: false,
                readers: Vec::new(),
                outcome: Outcome::Kept(Kept::ModelObserved),
            })
            .collect();
        return (fusion, census);
    }
    // By semantic process: its index in `processes`, when it is a member. By process: its
    // position in `members`.
    let mut member_of = vec![None; ir.processes.len()];
    let mut position = vec![NONE; processes.len()];
    for (at, &index) in members.iter().enumerate() {
        member_of[processes[index].semantic_process] = Some(index);
        position[index] = at;
    }
    let uses = Uses::of(ir, processes);
    let spawned = ir.spawns.iter().map(String::as_str).collect::<HashSet<_>>();
    // By position: the census entry, the assignment a group may take, its reads, and the
    // output and value of an intermediate.
    let mut census = Vec::with_capacity(members.len());
    let mut statements = Vec::with_capacity(members.len());
    let mut reads = Vec::with_capacity(members.len());
    let mut values = Vec::with_capacity(members.len());
    for &index in &members {
        let process = &processes[index];
        let started = spawned.contains(ir.processes[process.semantic_process].c_name());
        let statement = if started && !order.in_loop(process) {
            fusable(ir, order, process)
        } else {
            None
        };
        let (internal, readers, mut kept) = classify(ir, order, &uses, &member_of, process);
        let mut value = None;
        if kept.is_none() {
            let output = uses.outputs(process.semantic_process)[0];
            if !started {
                kept = Some(Kept::NoStart);
            } else {
                value = statement
                    .and_then(|statement| absorbable(ir, &uses, statement, output))
                    .map(|value| (output, value));
                if value.is_none() {
                    kept = Some(Kept::Shape);
                }
            }
        }
        reads.push(statement.map_or_else(Vec::new, |statement| read_summary(ir, &uses, statement)));
        statements.push(statement);
        values.push(value);
        // An intermediate's outcome is the grouping's, below.
        census.push(MemberCensus {
            process: index,
            internal,
            readers: if internal { readers } else { Vec::new() },
            outcome: Outcome::Kept(kept.unwrap_or(Kept::Unread)),
        });
    }
    let ranks = members
        .iter()
        .map(|&index| order.rank(&processes[index]))
        .collect::<Vec<_>>();
    let siblings = siblings::Siblings::of(
        ir,
        &uses,
        processes,
        &members,
        &member_of,
        &position,
        &ranks,
        &statements,
        &reads,
    );
    // Highest rank first: an intermediate's readers have a higher rank, so their groups are
    // known when it is taken.
    let mut descending = (0..members.len()).collect::<Vec<_>>();
    descending.sort_unstable_by_key(|&at| (Reverse(ranks[at]), at));
    // By position: a member of its group (`groups.find` gives the group); NONE for none.
    let mut root_of = vec![NONE; members.len()];
    let mut groups = Groups::new(members.len());
    // By sibling set: a member of the group its next root joins.
    let mut set_group = HashMap::<u32, usize>::new();
    for &at in &descending {
        if let Some((output, _)) = &values[at] {
            let joined = join(
                at,
                &census[at].readers,
                *output,
                &position,
                &ranks,
                &root_of,
                &reads,
                &mut groups,
                siblings.set(at).is_some(),
            )
            .and_then(|group| groups.admit(group, &reads[at]));
            match joined {
                Ok(group) => {
                    root_of[at] = group;
                    groups.add(at, group, &reads[at]);
                    continue;
                }
                Err(kept) => census[at].outcome = Outcome::Kept(kept),
            }
        }
        if let Some(statement) = statements[at] {
            root_of[at] = at;
            groups.root(at, ranks[at], &reads[at], uses.stored(statement));
            if let Some(set) = siblings.set(at) {
                let joined = set_group
                    .get(&set)
                    .is_some_and(|&other| groups.merge(&[other, at], 0).is_some());
                if !joined {
                    set_group.insert(set, at);
                }
            }
        }
    }
    // The members of each group by its representative, in position order.
    let mut grouped = HashMap::<usize, Vec<usize>>::new();
    for (at, &root) in root_of.iter().enumerate() {
        if root != NONE {
            let group = groups.find(at);
            grouped.entry(group).or_default().push(at);
        }
    }
    let mut grouped = grouped
        .into_values()
        .filter(|group| group.len() > 1)
        .collect::<Vec<_>>();
    grouped.sort_unstable_by_key(|group| group[0]);
    for group in grouped {
        // Its roots, the highest rank first, and its intermediates, lowest rank first: an order
        // of their dependencies.
        let mut roots = group
            .iter()
            .copied()
            .filter(|&at| root_of[at] == at)
            .collect::<Vec<_>>();
        roots.sort_unstable_by_key(|&at| (Reverse(ranks[at]), at));
        let mut intermediates = group
            .iter()
            .copied()
            .filter(|&at| root_of[at] != at)
            .collect::<Vec<_>>();
        intermediates.sort_unstable_by_key(|&at| (ranks[at], at));
        let root = roots[0];
        roots.sort_unstable_by_key(|&at| (ranks[at], at));
        let assignments = roots
            .iter()
            .filter_map(|&at| statements[at])
            .collect::<Vec<_>>();
        let siblings = roots.len() > 1;
        let mut body = fused_evaluation(
            ir,
            &uses,
            &assignments,
            &intermediates,
            &values,
            &reads,
            &group,
            siblings,
        );
        if siblings {
            body = siblings::coalesce(ir, &uses, body);
        }
        fusion.fused.insert(members[root], body);
        census[root].outcome = Outcome::Root;
        for &at in group.iter().filter(|&&at| at != root) {
            fusion.absorbed.insert(members[at], members[root]);
            census[at].outcome = Outcome::Absorbed {
                root: members[root],
            };
        }
    }
    (fusion, census)
}

/// The groups of members while they form: a union of positions, with each group's size, roots, the
/// rank of its roots and what its roots store and its members read (by its representative).
struct Groups {
    parent: Vec<usize>,
    size: Vec<usize>,
    roots: Vec<usize>,
    rank: Vec<u32>,
    stores: Vec<HashSet<u32>>,
    reads: Vec<HashSet<u32>>,
}

impl Groups {
    fn new(count: usize) -> Self {
        Self {
            parent: (0..count).collect(),
            size: vec![0; count],
            roots: vec![0; count],
            rank: vec![0; count],
            stores: vec![HashSet::new(); count],
            reads: vec![HashSet::new(); count],
        }
    }

    /// The representative of the group of `at`.
    fn find(&mut self, mut at: usize) -> usize {
        while self.parent[at] != at {
            self.parent[at] = self.parent[self.parent[at]];
            at = self.parent[at];
        }
        at
    }

    /// The most members the group of representative `group` may hold.
    fn bound(&self, group: usize) -> usize {
        if self.roots[group] > 1 {
            LLG_SIBLING_GROUP_MEMBERS
        } else {
            LLG_FUSE_GROUP_MEMBERS
        }
    }

    /// `at`, of rank `rank`, roots a group of its own, storing into `stored`.
    fn root(&mut self, at: usize, rank: u32, reads: &[Read], stored: Option<u32>) {
        self.size[at] = 1;
        self.roots[at] = 1;
        self.rank[at] = rank;
        self.stores[at].extend(stored);
        self.reads[at].extend(reads.iter().map(|read| read.storage));
    }

    /// Whether an intermediate reading `reads` may join `group`: below its bound, and reading
    /// nothing a root of it stores, which the group computes after its intermediates.
    fn admit(&mut self, group: usize, reads: &[Read]) -> Result<usize, Kept> {
        let group = self.find(group);
        if self.size[group] >= self.bound(group) {
            return Err(Kept::GroupFull);
        }
        if self.stores_any(group, reads) {
            return Err(Kept::GroupStores);
        }
        Ok(group)
    }

    /// Whether a root of the group of representative `group` stores what `reads` reads.
    fn stores_any(&self, group: usize, reads: &[Read]) -> bool {
        reads
            .iter()
            .any(|read| self.stores[group].contains(&read.storage))
    }

    /// Intermediate `at`, reading `reads`, joins `group`, which `admit` let it.
    fn add(&mut self, at: usize, group: usize, reads: &[Read]) {
        let group = self.find(group);
        self.parent[at] = group;
        self.size[group] += 1;
        self.reads[group].extend(reads.iter().map(|read| read.storage));
    }

    /// One group of the groups of `members`, when their roots have one rank (the union is
    /// evaluated where each of them was), the union and `extra` members more hold at most
    /// `LLG_SIBLING_GROUP_MEMBERS` members and none of its members reads what a root of another
    /// stores; else none, and nothing changes.
    fn merge(&mut self, members: &[usize], extra: usize) -> Option<usize> {
        let mut found = Vec::with_capacity(members.len());
        for &at in members {
            let group = self.find(at);
            if !found.contains(&group) {
                found.push(group);
            }
        }
        let [first, rest @ ..] = found.as_slice() else {
            return None;
        };
        if rest.is_empty() {
            return Some(*first);
        }
        let total = found.iter().map(|&group| self.size[group]).sum::<usize>() + extra;
        if total > LLG_SIBLING_GROUP_MEMBERS
            || rest
                .iter()
                .any(|&group| self.rank[group] != self.rank[*first])
        {
            return None;
        }
        for (index, &group) in found.iter().enumerate() {
            for &other in &found[index + 1..] {
                if self.stores[group]
                    .iter()
                    .any(|storage| self.reads[other].contains(storage))
                    || self.stores[other]
                        .iter()
                        .any(|storage| self.reads[group].contains(storage))
                {
                    return None;
                }
            }
        }
        let into = *first;
        for &group in rest {
            self.parent[group] = into;
            self.size[into] += self.size[group];
            self.roots[into] += self.roots[group];
            let stores = std::mem::take(&mut self.stores[group]);
            self.stores[into].extend(stores);
            let reads = std::mem::take(&mut self.reads[group]);
            self.reads[into].extend(reads);
        }
        Some(into)
    }
}

/// The group (a member of it) every reader of intermediate `intermediate`'s `output` belongs to,
/// or why the intermediate joins none. The groups of its readers merge when `sibling`, it being an
/// iteration of a generate loop's statement with siblings, and `Groups::merge` lets them.
#[allow(clippy::too_many_arguments)]
fn join(
    intermediate: usize,
    readers: &[usize],
    output: usize,
    position: &[usize],
    ranks: &[u32],
    root_of: &[usize],
    reads: &[Vec<Read>],
    groups: &mut Groups,
    sibling: bool,
) -> Result<usize, Kept> {
    let mut found = Vec::new();
    for &reader in readers {
        let at = position[reader];
        // A group computes its members lowest rank first.
        if ranks[at] <= ranks[intermediate] {
            return Err(Kept::ReaderRank);
        }
        let root = root_of[at];
        if root == NONE {
            return Err(Kept::ReaderShape);
        }
        let group = groups.find(root);
        if !found.contains(&group) {
            found.push(group);
        }
        if reads[at]
            .iter()
            .any(|read| read.storage as usize == output && !read.whole)
        {
            return Err(Kept::PartialRead);
        }
    }
    match found.as_slice() {
        [] => Err(Kept::Unread),
        [group] => Ok(*group),
        // Groups merge only for an intermediate that may join them.
        _ if sibling
            && found
                .iter()
                .any(|&group| groups.stores_any(group, &reads[intermediate])) =>
        {
            Err(Kept::GroupStores)
        }
        _ if sibling => groups.merge(&found, 1).ok_or(Kept::ReaderGroups),
        _ => Err(Kept::ReaderGroups),
    }
}

/// The evaluation of a group's root: `intermediates` (positions, lowest rank first) computed
/// into the reads of their outputs, then the roots' assignments `roots`, in order. `group` is
/// every member's position. With `inline_selects`, an intermediate whose value is a select of a
/// storage stands inline at every read, as cheap as a read of a local.
#[allow(clippy::too_many_arguments)]
fn fused_evaluation(
    ir: &IrModel,
    uses: &Uses,
    roots: &[&IrStmt],
    intermediates: &[usize],
    values: &[Option<(usize, IrExpr)>],
    reads: &[Vec<Read>],
    group: &[usize],
    inline_selects: bool,
) -> Vec<IrStmt> {
    let outputs = intermediates
        .iter()
        .filter_map(|&at| values[at].as_ref().map(|(output, _)| *output as u32))
        .collect::<HashSet<_>>();
    let mut counts = HashMap::new();
    for read in group.iter().flat_map(|&at| &reads[at]) {
        if outputs.contains(&read.storage) {
            *counts.entry(read.storage).or_insert(0u32) += read.count;
        }
    }
    // By storage: what a read of an intermediate's output becomes.
    let mut replacements = HashMap::<u32, IrExpr>::new();
    let mut body = Vec::with_capacity(intermediates.len() + roots.len());
    for (local, &at) in intermediates.iter().enumerate() {
        let Some((output, value)) = &values[at] else {
            continue;
        };
        let storage = *output as u32;
        let count = counts.get(&storage).copied().unwrap_or(0);
        if count == 0 {
            continue;
        }
        let mut value = value.clone();
        walk_expr_mut(&mut value, &mut |expression| {
            substitute(uses, &replacements, expression)
        });
        if count == 1 || (inline_selects && storage_select(&value)) {
            replacements.insert(storage, value);
            continue;
        }
        let ty = &ir.signals[*output].ty;
        let name = format!("__llg_fuse_{local}");
        replacements.insert(
            storage,
            IrExpr::new(
                IrExprKind::LocalRead(name.clone()),
                ty.width(),
                ty.signed(),
                None,
            ),
        );
        body.push(IrStmt::DeclLocal {
            name,
            width: ty.width(),
            signed: ty.signed(),
            init: Some(Box::new(value)),
            two_state: ty.two_state(),
        });
    }
    let mut assignments = roots
        .iter()
        .map(|&statement| statement.clone())
        .collect::<Vec<_>>();
    walk_stmts_mut(&mut assignments, &mut |expression| {
        substitute(uses, &replacements, expression)
    });
    body.extend(assignments);
    body
}

/// Whether `value` is a read of a storage or a constant select of one.
fn storage_select(value: &IrExpr) -> bool {
    let constant = |expression: &IrExpr| matches!(expression.kind, IrExprKind::Const(_));
    match &value.kind {
        IrExprKind::SigRead(_) => value.fill.is_none(),
        IrExprKind::PartSel { base, .. } => matches!(base.kind, IrExprKind::SigRead(_)),
        IrExprKind::BitSel { base, idx } => {
            matches!(base.kind, IrExprKind::SigRead(_)) && constant(idx)
        }
        IrExprKind::IdxPartSel {
            base,
            base_idx,
            width_expr,
            ..
        } => {
            matches!(base.kind, IrExprKind::SigRead(_))
                && constant(base_idx)
                && constant(width_expr)
        }
        _ => false,
    }
}

/// `expression` with a read of storage in `replacements` replaced by its value there.
fn substitute(uses: &Uses, replacements: &HashMap<u32, IrExpr>, expression: &mut IrExpr) {
    let IrExprKind::SigRead(signal) = expression.kind else {
        return;
    };
    if let Some(value) = uses
        .storage
        .get(signal)
        .and_then(|storage| replacements.get(storage))
    {
        *expression = value.clone();
    }
}

/// Whether member `process` keeps its output to members of its own instance, the reader
/// members of it, and the first reason it cannot be an intermediate apart from its shape.
fn classify(
    ir: &IrModel,
    order: &CombinationalOrder,
    uses: &Uses,
    member_of: &[Option<usize>],
    process: &ExecutionProcess,
) -> (bool, Vec<usize>, Option<Kept>) {
    let semantic = &ir.processes[process.semantic_process];
    let Some(instance) = semantic.instance().filter(|_| !semantic.port_link()) else {
        return (false, Vec::new(), Some(Kept::NoInstance));
    };
    let outputs = uses.outputs(process.semantic_process);
    if outputs.is_empty() || uses.array_writer[process.semantic_process] {
        return (false, Vec::new(), Some(Kept::NoSignalOutput));
    }
    let mut readers = Vec::new();
    for &output in &outputs {
        if uses.writers[output] != Who::Process(process.semantic_process as u32) {
            return (false, Vec::new(), Some(Kept::SharedOutput));
        }
        if uses.observed[output] {
            return (false, Vec::new(), Some(Kept::Observed));
        }
        if !uses.plain_storage(ir, output) {
            return (false, Vec::new(), Some(Kept::OutputStorage));
        }
        for &reader in uses.readers(output) {
            let reader = reader as usize;
            if reader == process.semantic_process {
                return (false, Vec::new(), Some(Kept::Loop));
            }
            let Some(member) = member_of[reader] else {
                return (false, Vec::new(), Some(Kept::Observed));
            };
            let other = &ir.processes[reader];
            if other.port_link() || other.instance() != Some(instance) {
                return (false, Vec::new(), Some(Kept::OtherInstance));
            }
            readers.push(member);
        }
    }
    readers.sort_unstable();
    readers.dedup();
    if readers.is_empty() {
        return (false, readers, Some(Kept::Unread));
    }
    let kept = if order.in_loop(process) {
        Some(Kept::Loop)
    } else if outputs.len() > 1 {
        Some(Kept::SeveralOutputs)
    } else {
        None
    };
    (true, readers, kept)
}

/// The one statement of member `process` when it is one blocking assignment from an expression
/// that computes a value and nothing else, evaluated without waiting first: an evaluation of it
/// that finds its inputs as they were stores what its target holds and nothing else.
fn fusable<'a>(
    ir: &IrModel,
    order: &CombinationalOrder,
    process: &'a ExecutionProcess,
) -> Option<&'a IrStmt> {
    let evaluation = order.evaluation(ir, process)?;
    if evaluation.waits_first || !evaluation.leading.is_empty() {
        return None;
    }
    let [statement] = evaluation.body else {
        return None;
    };
    let IrStmt::Assign {
        lhs,
        rhs,
        nba: false,
    } = statement.unlocated()
    else {
        return None;
    };
    let simple = match lhs {
        IrLhs::Whole(_) | IrLhs::Part(..) => true,
        IrLhs::Bit(_, index, _) => computes_only(index),
        IrLhs::IdxPart(_, base, width, ..) => computes_only(base) && computes_only(width),
        _ => false,
    };
    (simple && computes_only(rhs)).then_some(statement)
}

/// The value assignment `statement` gives `output` when it assigns the whole output, as a
/// reader sees the output: converted to the output's type.
fn absorbable(ir: &IrModel, uses: &Uses, statement: &IrStmt, output: usize) -> Option<IrExpr> {
    let IrStmt::Assign {
        lhs: IrLhs::Whole(target),
        rhs,
        ..
    } = statement.unlocated()
    else {
        return None;
    };
    if uses.storage[*target] as usize != output || rhs.fill.is_some() {
        return None;
    }
    let ty = &ir.signals[output].ty;
    if ty.width() == 0 {
        return None;
    }
    let mut value = rhs.clone();
    if value.width != ty.width() || value.signed != ty.signed() {
        value = IrExpr::new(
            IrExprKind::Convert { a: Box::new(value) },
            ty.width(),
            ty.signed(),
            None,
        );
    }
    if ty.two_state() && !matches!(value.kind, IrExprKind::ToTwoState { .. }) {
        value = IrExpr::new(
            IrExprKind::ToTwoState { a: Box::new(value) },
            ty.width(),
            ty.signed(),
            None,
        );
    }
    Some(value)
}

/// The storage `statement` reads, by storage.
fn read_summary(ir: &IrModel, uses: &Uses, statement: &IrStmt) -> Vec<Read> {
    let mut found = Vec::new();
    walk_stmts_mut(&mut [statement.clone()], &mut |expression| {
        let IrExprKind::SigRead(signal) = expression.kind else {
            return;
        };
        let Some(&storage) = uses.storage.get(signal) else {
            return;
        };
        let ty = &ir.signals[storage as usize].ty;
        found.push((
            storage,
            expression.width == ty.width()
                && expression.signed == ty.signed()
                && expression.fill.is_none(),
        ));
    });
    found.sort_unstable();
    let mut reads: Vec<Read> = Vec::with_capacity(found.len());
    for (storage, whole) in found {
        match reads.last_mut() {
            Some(read) if read.storage == storage => {
                read.count += 1;
                read.whole &= whole;
            }
            _ => reads.push(Read {
                storage,
                count: 1,
                whole,
            }),
        }
    }
    reads
}

/// Whether `expression` only computes a packed value from storage and constants: no call,
/// no message, no store, no array or object access.
fn computes_only(expression: &IrExpr) -> bool {
    match &expression.kind {
        IrExprKind::Const(_) | IrExprKind::SigRead(_) | IrExprKind::Fill(_) => true,
        IrExprKind::Bin { a, b, .. } => computes_only(a) && computes_only(b),
        IrExprKind::Un { a, .. }
        | IrExprKind::Resize { a }
        | IrExprKind::Convert { a }
        | IrExprKind::ToTwoState { a } => computes_only(a),
        IrExprKind::Mux { sel, a, b } => computes_only(sel) && computes_only(a) && computes_only(b),
        IrExprKind::Concat { parts } | IrExprKind::Replicate { parts, .. } => {
            parts.iter().all(computes_only)
        }
        IrExprKind::BitSel { base, idx } => computes_only(base) && computes_only(idx),
        IrExprKind::PartSel { base, .. } => computes_only(base),
        IrExprKind::IdxPartSel {
            base,
            base_idx,
            width_expr,
            ..
        } => computes_only(base) && computes_only(base_idx) && computes_only(width_expr),
        _ => false,
    }
}

/// Who reads or writes a storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    Nobody,
    Process(u32),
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

/// The storage-walk recorder: who reads and writes each storage (a signal and every
/// signal of its C name), by semantic process.
struct Uses {
    names: SignalNames,
    /// By signal: the first signal of its C name.
    storage: Vec<u32>,
    /// The process whose body, sensitivity list or trigger the walk is in.
    current: Option<u32>,
    /// (storage, process) of every read in a process, sorted and unique once built.
    reads: Vec<(u32, u32)>,
    /// `reads` by storage: `reads[read_starts[s]..read_starts[s + 1]]`.
    read_starts: Vec<u32>,
    /// (process, storage) of every store of a process, sorted and unique once built.
    stores: Vec<(u32, u32)>,
    store_starts: Vec<u32>,
    /// The processes of `stores` by storage: `store_writers[writer_starts[s]..writer_starts[s + 1]]`.
    store_writers: Vec<u32>,
    writer_starts: Vec<u32>,
    /// By storage.
    writers: Vec<Who>,
    /// By storage: read outside every process (an assertion, a subroutine, a monitor
    /// registration, a clocking block, the runtime), or a stored net-array cell.
    observed: Vec<bool>,
    /// By semantic process: it stores into an array.
    array_writer: Vec<bool>,
}

impl Uses {
    fn of(ir: &IrModel, processes: &[ExecutionProcess]) -> Self {
        let names = SignalNames::new(&ir.signals);
        let storage = ir
            .signals
            .iter()
            .enumerate()
            .map(|(index, signal)| names.get(signal.c_name()).unwrap_or(index) as u32)
            .collect::<Vec<_>>();
        let mut uses = Self {
            names,
            storage,
            current: None,
            reads: Vec::new(),
            read_starts: Vec::new(),
            stores: Vec::new(),
            store_starts: Vec::new(),
            store_writers: Vec::new(),
            writer_starts: Vec::new(),
            writers: vec![Who::Nobody; ir.signals.len()],
            observed: vec![false; ir.signals.len()],
            array_writer: vec![false; ir.processes.len()],
        };
        walk_storage_references(ir, Some(processes), &mut uses);
        // A net-array cell that stores a plain group's value is also read through its array
        // (element reads, array dependencies, whole-array uses), which the walk does not
        // attribute to the cell, so those readers are unknown here.
        for (signal, _) in ir
            .cell_stored_signals()
            .into_iter()
            .enumerate()
            .filter(|(_, stored)| *stored)
        {
            uses.observed[uses.storage[signal] as usize] = true;
        }
        uses.reads.sort_unstable();
        uses.reads.dedup();
        uses.read_starts = starts(
            uses.reads.iter().map(|(storage, _)| *storage),
            ir.signals.len(),
        );
        uses.stores.sort_unstable();
        uses.stores.dedup();
        uses.store_starts = starts(
            uses.stores.iter().map(|(process, _)| *process),
            ir.processes.len(),
        );
        let mut by_storage = uses
            .stores
            .iter()
            .map(|&(process, storage)| (storage, process))
            .collect::<Vec<_>>();
        by_storage.sort_unstable();
        uses.writer_starts = starts(
            by_storage.iter().map(|(storage, _)| *storage),
            ir.signals.len(),
        );
        uses.store_writers = by_storage.into_iter().map(|(_, process)| process).collect();
        uses
    }

    /// The processes that store into `storage`.
    fn writer_processes(&self, storage: usize) -> &[u32] {
        &self.store_writers
            [self.writer_starts[storage] as usize..self.writer_starts[storage + 1] as usize]
    }

    /// The storage assignment `statement` stores into, when it is a signal or a select of one.
    fn stored(&self, statement: &IrStmt) -> Option<u32> {
        let IrStmt::Assign { lhs, .. } = statement.unlocated() else {
            return None;
        };
        match lhs {
            IrLhs::Whole(signal)
            | IrLhs::Bit(signal, ..)
            | IrLhs::Part(signal, ..)
            | IrLhs::IdxPart(signal, ..) => self.storage.get(*signal).copied(),
            _ => None,
        }
    }

    /// The processes that read `storage`.
    fn readers(&self, storage: usize) -> impl Iterator<Item = &u32> {
        let range = self.read_starts[storage] as usize..self.read_starts[storage + 1] as usize;
        self.reads[range].iter().map(|(_, process)| process)
    }

    /// The storages process `semantic` stores into.
    fn outputs(&self, semantic: usize) -> Vec<usize> {
        let range = self.store_starts[semantic] as usize..self.store_starts[semantic + 1] as usize;
        self.stores[range]
            .iter()
            .map(|(_, storage)| *storage as usize)
            .collect()
    }

    /// Whether `storage` is a packed variable or a net stored as one: no alias view, net
    /// resolution or reference alias reads it apart from its signal.
    fn plain_storage(&self, ir: &IrModel, storage: usize) -> bool {
        let signal = &ir.signals[storage];
        !matches!(signal.ty, crate::sim::ir::IrType::Real { .. })
            && signal.net_alias().is_empty()
            && signal.net_driver().is_none()
            && signal.alias.is_none()
    }
}

/// CSR starts of `keys`, sorted, over `0..count`.
fn starts(keys: impl Iterator<Item = u32>, count: usize) -> Vec<u32> {
    let mut starts = vec![0u32; count + 1];
    for key in keys {
        starts[key as usize + 1] += 1;
    }
    for at in 0..count {
        starts[at + 1] += starts[at];
    }
    starts
}

impl StorageRefs for Uses {
    fn names(&self) -> &SignalNames {
        &self.names
    }

    fn read(&mut self, signal: usize) {
        let Some(&storage) = self.storage.get(signal) else {
            return;
        };
        match self.current {
            Some(process) => self.reads.push((storage, process)),
            None => self.observed[storage as usize] = true,
        }
    }

    fn write(&mut self, signal: usize) {
        let Some(&storage) = self.storage.get(signal) else {
            return;
        };
        let who = self.current.map_or(Who::Many, Who::Process);
        self.writers[storage as usize] = self.writers[storage as usize].join(who);
        if let Some(process) = self.current {
            self.stores.push((process, storage));
        }
    }

    fn body(&mut self, process: Option<usize>) {
        self.current = process.map(|process| process as u32);
    }

    fn sensitivity(&mut self, process: Option<usize>) {
        self.current = process.map(|process| process as u32);
    }

    fn initializer(&mut self, signal: usize, before_processes: bool) {
        // An initializer that runs before every process is no writer (T0-D1).
        if !before_processes {
            if let Some(&storage) = self.storage.get(signal) {
                self.writers[storage as usize] = Who::Many;
            }
        }
    }

    fn array_write(&mut self, _array: usize) {
        if let Some(process) = self.current {
            self.array_writer[process as usize] = true;
        }
    }

    fn array_initializer(&mut self, _array: usize, _before_processes: bool) {}
}

#[cfg(test)]
mod tests;
