//! Combinational members and the order the runtime evaluates them in.
//!
//! A member is a process that only computes stores from the storage it is
//! sensitive to: a zero-delay continuous assignment, port link or gate, or an
//! `always_comb`, `always_latch` or `always @*` procedure without any other
//! effect. The runtime takes a member whose sensitivity fired before any
//! other pending Active process, lowest rank first (decision T1-D15), so
//! logic that feeds other logic settles in one sweep.
//!
//! The rank is a position in a topological order of the member graph: member
//! A precedes member B when A writes storage B is sensitive to. The graph has
//! no data of its own. Its uses are each member's sensitivity list, which is
//! what the runtime subscribes to; its definitions are the typed write set of
//! a procedure and the targets of a continuous driver's body. Storage is
//! compared whole, so an edge may be false (two members touching different
//! bits); the runtime marks members from their real subscriptions and always
//! takes the lowest pending rank, so a false or missing edge only costs the
//! re-evaluation an unordered scheduler would do anyway. Members connected
//! through such storage form a cluster, whose ranks are contiguous.

use std::collections::HashMap;

use super::{ExecutionEffect, ExecutionProcess, ExecutionTerminator, ScheduleRegion, TriggerPlan};
use crate::sim::ir::{
    continuous_writes, IrContinuousDriver, IrDependency, IrLhs, IrModel, IrProcess, IrProcessKind,
    IrStmt,
};

/// The rank of every combinational member of a model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CombinationalOrder {
    /// By lowered process (`ExecutionProcess::semantic_process`): the
    /// member's rank, from 1, or 0 for any other process; with
    /// [`Self::DIRECT`] for a member that stores each target once.
    ranks: Vec<u32>,
    members: u32,
    clusters: u32,
}

impl CombinationalOrder {
    /// Added to the table entry of a member whose evaluation stores each of
    /// its targets once and calls nothing (the runtime's `LLG_COMB_DIRECT`):
    /// the value such a store leaves is the value the turn ends with, so the
    /// runtime marks the members that read it at the store.
    const DIRECT: u32 = 1 << 31;

    /// The rank of `process`, from 1, or 0 when it is no member.
    pub fn rank(&self, process: &ExecutionProcess) -> u32 {
        self.table_entry(process) & !Self::DIRECT
    }

    /// The entry of `process` in the model's rank table: its rank, with the
    /// runtime's `LLG_COMB_DIRECT` when it stores each target once.
    pub fn table_entry(&self, process: &ExecutionProcess) -> u32 {
        self.ranks
            .get(process.semantic_process)
            .copied()
            .unwrap_or(0)
    }

    /// How many processes are members.
    pub fn members(&self) -> usize {
        self.members as usize
    }

    /// How many clusters the members form.
    pub fn clusters(&self) -> usize {
        self.clusters as usize
    }

    /// Order the members of `processes`. `effects` gives the effects of
    /// statements, without those of a terminator; with [`Calls::Stateless`]
    /// a call of a function that keeps nothing between calls counts as its
    /// body alone.
    pub(super) fn of(
        ir: &IrModel,
        processes: &[ExecutionProcess],
        mut effects: impl FnMut(&[IrStmt], Calls) -> Vec<ExecutionEffect>,
    ) -> Self {
        let mut ranks = vec![0; ir.processes.len()];
        let staged = StagedNets::new(ir);
        let members = processes
            .iter()
            .enumerate()
            .filter(|(_, process)| is_member(ir, process, &staged, &mut effects))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        // A model past the runtime's rank type has no members: the ranks are
        // an order, so dropping some of them would change it.
        if members.is_empty() || members.len() >= Self::DIRECT as usize {
            return Self {
                ranks,
                members: 0,
                clusters: 0,
            };
        }
        // The same holds for a graph past the node type.
        let Some(graph) = MemberGraph::new(ir, processes, &members) else {
            return Self {
                ranks,
                members: 0,
                clusters: 0,
            };
        };
        let position = graph.topological_positions();
        let cluster = graph.clusters();
        // A cluster is named by its first member, so clusters follow each
        // other in process order; a cluster's members in topological order.
        let mut order = (0..members.len() as u32).collect::<Vec<_>>();
        order.sort_unstable_by_key(|&member| (cluster[member as usize], position[member as usize]));
        for (rank, &member) in order.iter().enumerate() {
            let process = &processes[members[member as usize]];
            let direct = stores_each_target_once(ir, process, &mut effects);
            ranks[process.semantic_process] =
                (rank as u32 + 1) | if direct { Self::DIRECT } else { 0 };
        }
        let clusters = cluster
            .iter()
            .enumerate()
            .filter(|(member, &first)| *member as u32 == first)
            .count();
        Self {
            ranks,
            members: members.len() as u32,
            clusters: clusters as u32,
        }
    }
}

/// Whether `process` is a combinational member: each condition is a
/// compile-time fact, and a process that fails one stays an ordinary process.
fn is_member(
    ir: &IrModel,
    process: &ExecutionProcess,
    staged: &StagedNets,
    effects: &mut impl FnMut(&[IrStmt], Calls) -> Vec<ExecutionEffect>,
) -> bool {
    let Some(semantic) = ir.processes.get(process.semantic_process) else {
        return false;
    };
    // Program and checker processes resume in the Reactive region, which has
    // its own order; a callback host is never spawned.
    if process.region != ScheduleRegion::Active
        || semantic.is_program()
        || semantic.is_checker()
        || semantic.callback_host()
        || !member_kind(semantic)
    {
        return false;
    }
    let Some((reads, body)) = evaluation(semantic, process) else {
        return false;
    };
    if reads.is_empty() {
        return false;
    }
    // A sequential primitive advances its state once per evaluation and
    // compares its inputs with those of the evaluation before.
    if body
        .iter()
        .any(|operation| matches!(operation.unlocated(), IrStmt::UdpStep { .. }))
    {
        return false;
    }
    // A store into a net with a delay stage schedules the net's change, and a
    // module path reads its conditions and input times at that moment.
    if semantic.continuous() && staged.driven_by(ir, body) {
        return false;
    }
    // Only stores: every other effect (a delayed or nonblocking update, a
    // suspension, a trigger, a fork, a disable, a system or foreign call)
    // has an order of its own among the processes that a member gives up.
    stores_only(&effects(body, Calls::Stateless))
}

/// How an effect walk for the member question treats calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Calls {
    /// Every call is a runtime service, as for every other consumer.
    Services,
    /// A call of a function that keeps nothing between calls adds only the
    /// effects of its body.
    Stateless,
}

fn stores_only(effects: &[ExecutionEffect]) -> bool {
    effects.iter().all(|effect| {
        matches!(
            effect,
            ExecutionEffect::ImmediateStore | ExecutionEffect::Terminate
        )
    })
}

/// Whether an evaluation of member `process` is one assignment to one target
/// that calls nothing: no second store of the turn can undo the first, so
/// the value at the store is the value at the check that ends the turn.
fn stores_each_target_once(
    ir: &IrModel,
    process: &ExecutionProcess,
    effects: &mut impl FnMut(&[IrStmt], Calls) -> Vec<ExecutionEffect>,
) -> bool {
    let Some((_, body)) = ir
        .processes
        .get(process.semantic_process)
        .and_then(|semantic| evaluation(semantic, process))
    else {
        return false;
    };
    let mut statements = body;
    loop {
        let [statement] = statements else {
            return false;
        };
        match statement.unlocated() {
            IrStmt::Block(inner) => statements = inner,
            IrStmt::Assign {
                lhs, nba: false, ..
            } => {
                // A concatenation target is several stores.
                return !matches!(lhs, IrLhs::Stream { .. })
                    && stores_only(&effects(body, Calls::Services));
            }
            _ => return false,
        }
    }
}

/// The nets whose drivers' writes pass through a stage that schedules the
/// net's change (a net delay or a module path destination) instead of
/// changing the net.
struct StagedNets {
    /// By net group.
    groups: Vec<bool>,
    /// By array: a net array with a cell on such a group.
    arrays: Vec<bool>,
}

impl StagedNets {
    fn new(ir: &IrModel) -> Self {
        let mut groups = ir
            .net_groups
            .iter()
            .map(|group| group.propagation_delay().is_some() || group.runtime_delay())
            .collect::<Vec<_>>();
        for destination in ir.module_paths.iter().flat_map(|set| &set.destinations) {
            if let Some(group) = groups.get_mut(destination.group()) {
                *group = true;
            }
        }
        let mut staged = Self {
            groups,
            arrays: Vec::new(),
        };
        staged.arrays = ir
            .arrays
            .iter()
            .map(|array| {
                array
                    .net_elements
                    .iter()
                    .any(|&(_, signal)| staged.signal(ir, signal))
            })
            .collect();
        staged
    }

    fn signal(&self, ir: &IrModel, signal: usize) -> bool {
        // A group the table does not know counts as staged.
        let group = |group: usize| self.groups.get(group).copied().unwrap_or(true);
        ir.signals.get(signal).is_some_and(|signal| {
            signal.net_driver().is_some_and(|(net, _)| group(net))
                || signal
                    .net_alias()
                    .iter()
                    .any(|binding| group(binding.group()))
        })
    }

    /// Whether a continuous driver's `body` assigns such a net.
    fn driven_by(&self, ir: &IrModel, body: &[IrStmt]) -> bool {
        let mut signals = Vec::new();
        let mut arrays = Vec::new();
        for operation in body {
            continuous_writes(operation, &mut signals, &mut arrays);
        }
        signals.into_iter().any(|signal| self.signal(ir, signal))
            || arrays
                .into_iter()
                .any(|array| self.arrays.get(array).copied().unwrap_or(true))
    }
}

/// The sensitivity list of a process whose every turn is one evaluation, and
/// the statements of that evaluation: one block that evaluates and then waits
/// on the list (a continuous driver, `always_comb`, `always_latch`), or the
/// `always @* statement` procedure, which waits first.
fn evaluation<'a>(
    semantic: &IrProcess,
    process: &'a ExecutionProcess,
) -> Option<(&'a [IrDependency], &'a [IrStmt])> {
    let [block] = process.blocks.as_slice() else {
        return None;
    };
    if process.entry != 0 {
        return None;
    }
    match &block.terminator {
        ExecutionTerminator::Suspend {
            trigger: TriggerPlan::Signals(reads),
            resume: 0,
            region: ScheduleRegion::Active,
        } => Some((reads, &block.operations)),
        ExecutionTerminator::Jump { target: 0 } if semantic.kind() == IrProcessKind::Always => {
            let (first, body) = block.operations.split_first()?;
            match first.unlocated() {
                IrStmt::WaitAny {
                    sens,
                    refresh: false,
                } => Some((sens, body)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The process kinds that describe combinational logic. Other synthetic
/// sensitivity loops (module path stamps, timing check terminals, switch
/// controls, `disable iff` conditions, clocking) serve the runtime in an
/// order of their own.
fn member_kind(process: &IrProcess) -> bool {
    match process.kind() {
        IrProcessKind::Synthetic => matches!(
            process.continuous,
            Some(
                IrContinuousDriver::Assignment
                    | IrContinuousDriver::PortLink
                    | IrContinuousDriver::Primitive
                    | IrContinuousDriver::UnconnectedDrive
            )
        ),
        IrProcessKind::Always | IrProcessKind::Comb | IrProcessKind::Latch => true,
        IrProcessKind::Initial | IrProcessKind::Final | IrProcessKind::FlipFlop => false,
    }
}

/// The storage a dependency or a write names, as a whole.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum StorageKey<'a> {
    Named(&'a str),
    Array(usize),
    Container(usize),
    Object(usize),
    NativeValue(usize),
}

impl<'a> StorageKey<'a> {
    /// The key of a dependency with static storage. A dependency resolved
    /// when the wait arms (a virtual-interface member) has none.
    fn of(dependency: &'a IrDependency) -> Option<Self> {
        match dependency {
            IrDependency::PackedRange { storage, .. } => Self::of(storage),
            IrDependency::Scalar(name) | IrDependency::Real(name) => Some(Self::Named(name)),
            IrDependency::ArrayElement { array, .. } | IrDependency::ArrayContents(array) => {
                Some(Self::Array(*array))
            }
            IrDependency::ContainerContents(container)
            | IrDependency::ContainerShape(container) => Some(Self::Container(*container)),
            IrDependency::Object(object) => Some(Self::Object(*object)),
            IrDependency::NativeValue(value) => Some(Self::NativeValue(*value)),
            IrDependency::SharedCell { .. }
            | IrDependency::SharedNative { .. }
            | IrDependency::RefFormal { .. }
            | IrDependency::NativeRefFormal { .. }
            | IrDependency::NativeAccess(_) => None,
        }
    }
}

/// The graph node of each storage a member reads or writes, numbered after
/// the members in order of first use.
struct StorageNodes<'a> {
    first: usize,
    nodes: HashMap<StorageKey<'a>, u32>,
}

impl<'a> StorageNodes<'a> {
    fn node(&mut self, key: StorageKey<'a>) -> u32 {
        let next = (self.first + self.nodes.len()) as u32;
        *self.nodes.entry(key).or_insert(next)
    }
}

/// Members and the storage that joins them: an edge runs from a member to
/// each storage it writes and from a storage to each member sensitive to it,
/// so the graph is linear in the dependencies however many members write and
/// read one storage.
struct MemberGraph {
    members: usize,
    /// Successors of node `n` are `edges[starts[n]..starts[n + 1]]`. Nodes
    /// `0..members` are members in process order; the others are storage.
    starts: Vec<u32>,
    edges: Vec<u32>,
}

impl MemberGraph {
    fn new(ir: &IrModel, processes: &[ExecutionProcess], members: &[usize]) -> Option<Self> {
        let mut storage = StorageNodes {
            first: members.len(),
            nodes: HashMap::new(),
        };
        // (from, to), deduplicated below.
        let mut pairs = Vec::new();
        for (member, &index) in members.iter().enumerate() {
            let process = &processes[index];
            let semantic = &ir.processes[process.semantic_process];
            let Some((reads, body)) = evaluation(semantic, process) else {
                continue;
            };
            for key in reads.iter().filter_map(StorageKey::of) {
                pairs.push((storage.node(key), member as u32));
            }
            for key in semantic.writes().iter().filter_map(StorageKey::of) {
                pairs.push((member as u32, storage.node(key)));
            }
            if semantic.continuous() {
                let mut signals = Vec::new();
                let mut arrays = Vec::new();
                for operation in body {
                    continuous_writes(operation, &mut signals, &mut arrays);
                }
                for signal in signals {
                    let root = ir.signals[signal].alias.unwrap_or(signal);
                    let key = StorageKey::Named(ir.signals[root].c_name());
                    pairs.push((member as u32, storage.node(key)));
                }
                for array in arrays {
                    pairs.push((member as u32, storage.node(StorageKey::Array(array))));
                }
            }
        }
        pairs.sort_unstable();
        pairs.dedup();
        let nodes = members.len() + storage.nodes.len();
        if u32::try_from(nodes).is_err() || u32::try_from(pairs.len()).is_err() {
            return None;
        }
        let mut starts = vec![0u32; nodes + 1];
        for &(from, _) in &pairs {
            starts[from as usize + 1] += 1;
        }
        for node in 0..nodes {
            starts[node + 1] += starts[node];
        }
        let edges = pairs.iter().map(|&(_, to)| to).collect();
        Some(Self {
            members: members.len(),
            starts,
            edges,
        })
    }

    fn nodes(&self) -> usize {
        self.starts.len() - 1
    }

    fn successors(&self, node: u32) -> &[u32] {
        &self.edges[self.starts[node as usize] as usize..self.starts[node as usize + 1] as usize]
    }

    /// By member: its position in a topological order of the strongly
    /// connected components. Among the components whose writers are all
    /// placed, the one with the lowest member comes next, and the members of
    /// one component follow each other in process order. So the order stays
    /// as close to the processes' own order as the dependencies allow, and
    /// members that run one after the other tend to sit in one instance.
    fn topological_positions(&self) -> Vec<u32> {
        let (component, components) = self.components();
        let nodes = self.nodes();
        // The nodes of each component, ascending, and the number of edges
        // that enter it from another component.
        let mut starts = vec![0u32; components as usize + 1];
        for &of in &component {
            starts[of as usize + 1] += 1;
        }
        for at in 0..components as usize {
            starts[at + 1] += starts[at];
        }
        let mut next = starts.clone();
        let mut grouped = vec![0u32; nodes];
        for node in 0..nodes as u32 {
            let slot = &mut next[component[node as usize] as usize];
            grouped[*slot as usize] = node;
            *slot += 1;
        }
        let mut entering = vec![0u32; components as usize];
        for node in 0..nodes as u32 {
            for &successor in self.successors(node) {
                if component[successor as usize] != component[node as usize] {
                    entering[component[successor as usize] as usize] += 1;
                }
            }
        }
        // Ready components by their lowest node: a member's index, which is
        // below that of every storage node, or a storage node's for storage
        // no loop joins to a member.
        let mut ready = (0..components)
            .filter(|&at| entering[at as usize] == 0)
            .map(|at| std::cmp::Reverse((grouped[starts[at as usize] as usize], at)))
            .collect::<std::collections::BinaryHeap<_>>();
        let mut position = vec![0u32; self.members];
        let mut placed = 0u32;
        while let Some(std::cmp::Reverse((_, at))) = ready.pop() {
            let members = &grouped[starts[at as usize] as usize..starts[at as usize + 1] as usize];
            for &node in members {
                if (node as usize) < self.members {
                    position[node as usize] = placed;
                    placed += 1;
                }
                for &successor in self.successors(node) {
                    let to = component[successor as usize];
                    if to == at {
                        continue;
                    }
                    entering[to as usize] -= 1;
                    if entering[to as usize] == 0 {
                        ready.push(std::cmp::Reverse((
                            grouped[starts[to as usize] as usize],
                            to,
                        )));
                    }
                }
            }
        }
        position
    }

    /// By node: its strongly connected component, and the number of
    /// components. The walk keeps its own stack: logic is as deep as the
    /// design makes it.
    fn components(&self) -> (Vec<u32>, u32) {
        const UNSEEN: u32 = u32::MAX;
        let nodes = self.nodes();
        let mut index = vec![UNSEEN; nodes];
        let mut low = vec![0u32; nodes];
        let mut on_stack = vec![false; nodes];
        let mut stack = Vec::new();
        let mut walk: Vec<(u32, u32)> = Vec::new();
        let mut next_index = 0u32;
        let mut component = vec![0u32; nodes];
        let mut components = 0u32;
        for root in 0..nodes as u32 {
            if index[root as usize] != UNSEEN {
                continue;
            }
            walk.push((root, 0));
            while let Some(&mut (node, ref mut child)) = walk.last_mut() {
                let at = node as usize;
                if *child == 0 {
                    index[at] = next_index;
                    low[at] = next_index;
                    next_index += 1;
                    stack.push(node);
                    on_stack[at] = true;
                }
                if let Some(&successor) = self.successors(node).get(*child as usize) {
                    *child += 1;
                    if index[successor as usize] == UNSEEN {
                        walk.push((successor, 0));
                    } else if on_stack[successor as usize] {
                        low[at] = low[at].min(index[successor as usize]);
                    }
                    continue;
                }
                walk.pop();
                if let Some(&(parent, _)) = walk.last() {
                    low[parent as usize] = low[parent as usize].min(low[at]);
                }
                if low[at] == index[at] {
                    while let Some(member) = stack.pop() {
                        on_stack[member as usize] = false;
                        component[member as usize] = components;
                        if member == node {
                            break;
                        }
                    }
                    components += 1;
                }
            }
        }
        (component, components)
    }

    /// By member: the first member of its cluster. Storage joins the members
    /// that write it with those sensitive to it; storage no member writes
    /// joins nothing (two members reading one register are not one cluster).
    fn clusters(&self) -> Vec<u32> {
        let nodes = self.nodes();
        let mut parent = (0..nodes as u32).collect::<Vec<_>>();
        fn find(parent: &mut [u32], mut node: u32) -> u32 {
            while parent[node as usize] != node {
                parent[node as usize] = parent[parent[node as usize] as usize];
                node = parent[node as usize];
            }
            node
        }
        let mut written = vec![false; nodes];
        for member in 0..self.members as u32 {
            for &storage in self.successors(member) {
                written[storage as usize] = true;
                let (a, b) = (find(&mut parent, member), find(&mut parent, storage));
                parent[a.max(b) as usize] = a.min(b);
            }
        }
        for storage in self.members as u32..nodes as u32 {
            if !written[storage as usize] {
                continue;
            }
            for &reader in self.successors(storage) {
                let (a, b) = (find(&mut parent, storage), find(&mut parent, reader));
                parent[a.max(b) as usize] = a.min(b);
            }
        }
        // The smaller node wins every union, so a root is the first member.
        (0..self.members as u32)
            .map(|member| find(&mut parent, member))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::execution::ExecutionModel;
    use crate::sim::ir::{IrExpr, IrExprKind, IrLhs, IrModelParts, IrShape, IrSignal, IrType};
    use crate::sim::semantic::Origin;

    const A: usize = 0;
    const B: usize = 1;
    const X: usize = 2;
    const Y: usize = 3;
    const Z: usize = 4;
    const NAMES: [&str; 5] = ["a", "b", "x", "y", "z"];

    fn assign(target: usize, source: usize, nba: bool) -> IrStmt {
        IrStmt::Assign {
            lhs: IrLhs::Whole(target),
            rhs: IrExpr::new(IrExprKind::SigRead(source), 1, false, None),
            nba,
        }
    }

    fn sensitive_to(reads: &[usize]) -> Vec<IrDependency> {
        reads
            .iter()
            .map(|&signal| IrDependency::scalar(NAMES[signal]))
            .collect()
    }

    /// The continuous assignment `target = reads[0]`, sensitive to `reads`.
    fn driver(name: &str, target: usize, reads: &[usize]) -> IrProcess {
        IrProcess::new(
            name.to_owned(),
            format!("top.{name}"),
            IrShape::SensLoop {
                reads: sensitive_to(reads),
            },
            Vec::new(),
            vec![assign(target, reads[0], false)],
        )
        .into_continuous_assignment()
    }

    fn procedure(name: &str, kind: IrProcessKind, shape: IrShape, body: Vec<IrStmt>) -> IrProcess {
        IrProcess::new_with_kind(
            name.to_owned(),
            format!("top.{name}"),
            kind,
            shape,
            Vec::new(),
            body,
            Origin::Synthetic {
                reason: "combinational order test".to_owned(),
            },
        )
    }

    fn lowered(processes: Vec<IrProcess>) -> ExecutionModel {
        let signals = NAMES
            .iter()
            .map(|name| {
                IrSignal::new(
                    (*name).to_owned(),
                    None,
                    IrType::packed(1, false).unwrap(),
                    None,
                )
                .unwrap()
            })
            .collect();
        let spawns = processes
            .iter()
            .map(|process| process.c_name().to_owned())
            .collect();
        let ir = IrModel::from_parts(
            "top".into(),
            1,
            IrModelParts {
                signals,
                processes,
                spawns,
                ..IrModelParts::default()
            },
        )
        .unwrap();
        ExecutionModel::lower(ir).unwrap()
    }

    /// The ranks of `processes`, in their order, and the number of clusters.
    fn ranks(processes: Vec<IrProcess>) -> (Vec<u32>, usize) {
        let model = lowered(processes);
        let order = model.combinational();
        let ranks = model
            .processes()
            .iter()
            .map(|process| order.rank(process))
            .collect::<Vec<_>>();
        assert_eq!(
            order.members(),
            ranks.iter().filter(|rank| **rank != 0).count()
        );
        (ranks, order.clusters())
    }

    #[test]
    fn a_writer_precedes_its_readers_whatever_the_process_order() {
        // z = y, y = x, x = a, declared from the last level to the first.
        let (ranks, clusters) = ranks(vec![
            driver("pz", Z, &[Y]),
            driver("py", Y, &[X, B]),
            driver("px", X, &[A]),
        ]);
        assert_eq!(ranks, [3, 2, 1]);
        assert_eq!(clusters, 1);
    }

    #[test]
    fn logic_that_shares_only_an_input_forms_clusters_in_process_order() {
        // x and y both read a, which no member writes; z reads y.
        let (ranks, clusters) = ranks(vec![
            driver("px", X, &[A]),
            driver("pz", Z, &[Y]),
            driver("py", Y, &[A]),
        ]);
        // px alone; then the cluster of pz and py, py first.
        assert_eq!(ranks, [1, 3, 2]);
        assert_eq!(clusters, 2);
    }

    #[test]
    fn a_loop_keeps_its_members_in_process_order_before_the_logic_behind_it() {
        // x = y and y = x form a loop that z = y reads.
        let (ranks, clusters) = ranks(vec![
            driver("pz", Z, &[Y]),
            driver("px", X, &[Y]),
            driver("py", Y, &[X]),
        ]);
        assert_eq!(ranks, [3, 1, 2]);
        assert_eq!(clusters, 1);
    }

    #[test]
    fn a_process_with_another_effect_or_shape_is_no_member() {
        let sens = || IrShape::SensLoop {
            reads: sensitive_to(&[A]),
        };
        let (ranks, clusters) = ranks(vec![
            // always_comb x = a;
            procedure(
                "member",
                IrProcessKind::Comb,
                sens(),
                vec![assign(X, A, false)],
            ),
            // always_comb y <= a;
            procedure("nba", IrProcessKind::Comb, sens(), vec![assign(Y, A, true)]),
            // always_comb begin z = a; $finish; end
            procedure(
                "service",
                IrProcessKind::Comb,
                sens(),
                vec![assign(Z, A, false), IrStmt::Finish],
            ),
            // A synthetic sensitivity loop that is no continuous driver.
            procedure(
                "synthetic",
                IrProcessKind::Synthetic,
                sens(),
                vec![assign(B, A, false)],
            ),
            // A constant driver has nothing to wait on.
            IrProcess::new(
                "constant".to_owned(),
                "top.constant".to_owned(),
                IrShape::RunOnce,
                Vec::new(),
                vec![assign(B, A, false)],
            )
            .into_continuous_assignment(),
        ]);
        assert_eq!(ranks, [1, 0, 0, 0, 0]);
        assert_eq!(clusters, 1);
    }

    #[test]
    fn only_one_assignment_to_one_target_is_marked_direct() {
        let sens = || IrShape::SensLoop {
            reads: sensitive_to(&[A, B]),
        };
        let model = lowered(vec![
            driver("one", X, &[A]),
            // always_comb begin y = a; y = b; end
            procedure(
                "twice",
                IrProcessKind::Comb,
                sens(),
                vec![assign(Y, A, false), assign(Y, B, false)],
            ),
            // always_comb begin z = a; end
            procedure(
                "block",
                IrProcessKind::Comb,
                sens(),
                vec![IrStmt::Block(vec![assign(Z, A, false)])],
            ),
        ]);
        let order = model.combinational();
        let entries = model
            .processes()
            .iter()
            .map(|process| order.table_entry(process))
            .collect::<Vec<_>>();
        let direct = CombinationalOrder::DIRECT;
        assert_eq!(entries, [1 | direct, 2, 3 | direct]);
    }

    #[test]
    fn always_at_star_is_a_member_when_its_wait_comes_first() {
        let wait = |refresh| IrStmt::WaitAny {
            sens: sensitive_to(&[A]),
            refresh,
        };
        let (ranks, _) = ranks(vec![
            // always @* x = a;
            procedure(
                "star",
                IrProcessKind::Always,
                IrShape::Loop,
                vec![wait(false), assign(X, A, false)],
            ),
            // always begin y = a; @*; end
            procedure(
                "late",
                IrProcessKind::Always,
                IrShape::Loop,
                vec![assign(Y, A, false), wait(false)],
            ),
            // A wait the process evaluates itself after a resume.
            procedure(
                "refresh",
                IrProcessKind::Always,
                IrShape::Loop,
                vec![wait(true), assign(Z, A, false)],
            ),
        ]);
        assert_eq!(ranks, [1, 0, 0]);
    }
}
