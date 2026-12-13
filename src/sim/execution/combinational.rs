//! Combinational members and the order the runtime evaluates them in.
//!
//! A member is a process that only computes stores from what it is sensitive to: a
//! zero-delay continuous assignment, port link or gate, or an `always_comb`, `always_latch`
//! or `always @*` procedure with no other effect. It renders as a plain function. One settle
//! pass evaluates the members whose inputs changed before any other pending Active process,
//! lowest rank first and in mark order within a rank (decision T1-D15), so logic feeding
//! other logic settles in one sweep.
//!
//! Rank: 1 for a member reading no member's output, else one more than the highest rank of
//! the writers it reads. Storage is compared whole, so an edge may be false or missing; the
//! runtime marks members from their real subscriptions and takes the lowest pending rank,
//! so that costs only the re-evaluation an unordered scheduler would do anyway.

use std::collections::HashMap;

use std::collections::HashSet;

use super::{
    ExecutionEffect, ExecutionProcess, ExecutionTerminator, ScheduleRegion, TriggerPlan,
    TriggerStorage,
};
use crate::sim::ir::{
    continuous_writes, IrContinuousDriver, IrDependency, IrModel, IrProcess, IrProcessKind, IrStmt,
};

/// The rank of every combinational member of a model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CombinationalOrder {
    /// By lowered process (`ExecutionProcess::semantic_process`): the
    /// member's rank, from 1, or 0 for any other process.
    ranks: Vec<u32>,
    /// By lowered process, like `ranks` (empty without members): whether the
    /// member shares a loop of the logic with another member.
    looped: Vec<bool>,
    /// By lowered process, like `looped`: the only member that stores into
    /// what the member reads (a lowered process index), or `u32::MAX` for
    /// none or several.
    feeders: Vec<u32>,
    members: u32,
    /// The highest rank.
    highest: u32,
}

/// What one evaluation of a member is: the function the model renders in
/// place of its process.
#[derive(Clone, Copy, Debug)]
pub struct MemberEvaluation<'a> {
    /// The member's dependency list: what its wait arms on, each with
    /// storage that stays put for the whole run.
    pub reads: &'a [IrDependency],
    /// The statements in front of the wait of a member that waits first
    /// (statement coverage hits): they run once when it starts and after
    /// each evaluation, where its loop ran them before each wait.
    pub leading: &'a [IrStmt],
    /// The statements of one evaluation.
    pub body: &'a [IrStmt],
    /// The member waits before its first evaluation (`always @*`).
    pub waits_first: bool,
}

impl CombinationalOrder {
    /// The largest rank the runtime takes (`uint32_t`, with room for its
    /// one empty queue behind the last rank).
    const MAX_RANK: u32 = u32::MAX - 1;

    /// The rank of `process`, from 1, or 0 when it is no member.
    pub fn rank(&self, process: &ExecutionProcess) -> u32 {
        self.ranks
            .get(process.semantic_process)
            .copied()
            .unwrap_or(0)
    }

    /// The evaluation of `process` when it is a member.
    pub fn evaluation<'a>(
        &self,
        ir: &IrModel,
        process: &'a ExecutionProcess,
    ) -> Option<MemberEvaluation<'a>> {
        if self.rank(process) == 0 {
            return None;
        }
        evaluation(ir.processes.get(process.semantic_process)?, process)
    }

    /// Whether member `process` shares a loop of the logic (a strongly
    /// connected component of the graph) with another member.
    pub fn in_loop(&self, process: &ExecutionProcess) -> bool {
        self.looped
            .get(process.semantic_process)
            .copied()
            .unwrap_or(false)
    }

    /// The only member that stores into anything member `process` reads, by
    /// lowered process index: `None` when no member or several do, or the
    /// member reads its own output.
    pub fn sole_feeder(&self, process: &ExecutionProcess) -> Option<usize> {
        self.feeders
            .get(process.semantic_process)
            .filter(|&&feeder| feeder != u32::MAX)
            .map(|&feeder| feeder as usize)
    }

    /// How many processes are members.
    pub fn members(&self) -> usize {
        self.members as usize
    }

    /// The highest rank of a member: every rank from 1 to it is in use.
    pub fn highest_rank(&self) -> u32 {
        self.highest
    }

    /// Rank the members of `processes`. `effects` gives the effects of
    /// statements, without those of a terminator; a call of a function that
    /// keeps nothing between calls counts as its body alone.
    pub(super) fn of(
        ir: &IrModel,
        processes: &[ExecutionProcess],
        mut effects: impl FnMut(&[IrStmt]) -> Vec<ExecutionEffect>,
    ) -> Self {
        let mut ranks = vec![0; ir.processes.len()];
        let staged = StagedNets::new(ir);
        let storage = StaticStorage::new(ir);
        let members = processes
            .iter()
            .enumerate()
            .filter(|(_, process)| is_member(ir, process, &staged, &storage, &mut effects))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        // A model past the runtime's member index has no members: the ranks
        // are an order, so dropping some of them would change it.
        if members.is_empty() || members.len() >= Self::MAX_RANK as usize {
            return Self {
                ranks,
                looped: Vec::new(),
                feeders: Vec::new(),
                members: 0,
                highest: 0,
            };
        }
        // The same holds for a graph past the node type.
        let Some(graph) = MemberGraph::new(ir, processes, &members) else {
            return Self {
                ranks,
                looped: Vec::new(),
                feeders: Vec::new(),
                members: 0,
                highest: 0,
            };
        };
        let (component, components) = graph.components();
        let (levels, highest) = graph.levels(&component, components);
        // Members per component: a loop has two or more.
        let mut sizes = vec![0u32; components as usize];
        for &of in &component[..members.len()] {
            sizes[of as usize] += 1;
        }
        let sole = graph.feeders(&component, components);
        let mut looped = vec![false; ir.processes.len()];
        let mut feeders = vec![u32::MAX; ir.processes.len()];
        for (member, (&index, level)) in members.iter().zip(levels).enumerate() {
            let semantic = processes[index].semantic_process;
            ranks[semantic] = level + 1;
            looped[semantic] = sizes[component[member] as usize] > 1;
            if let Some(&feeder) = members.get(sole[member] as usize) {
                feeders[semantic] = processes[feeder].semantic_process as u32;
            }
        }
        Self {
            ranks,
            looped,
            feeders,
            members: members.len() as u32,
            highest,
        }
    }
}

/// Whether `process` is a combinational member: each condition is a
/// compile-time fact, and a process that fails one stays an ordinary process.
fn is_member(
    ir: &IrModel,
    process: &ExecutionProcess,
    staged: &StagedNets,
    storage: &StaticStorage,
    effects: &mut impl FnMut(&[IrStmt]) -> Vec<ExecutionEffect>,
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
    // A procedure of a model with the VPI catalog is a VPI thread (37.40):
    // an application may watch it start and run, which a function does not.
    if ir.vpi_catalog && semantic.kind() != IrProcessKind::Synthetic {
        return false;
    }
    let Some(MemberEvaluation {
        reads,
        leading,
        body,
        ..
    }) = evaluation(semantic, process)
    else {
        return false;
    };
    // The runtime takes the list once, when the member describes itself, so
    // each dependency must name the same storage for the whole run.
    if reads.is_empty() || !reads.iter().all(|read| storage.holds(ir, read)) {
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
    stores_only(&effects(body)) && stores_only(&effects(leading))
}

fn stores_only(effects: &[ExecutionEffect]) -> bool {
    effects.iter().all(|effect| {
        matches!(
            effect,
            ExecutionEffect::ImmediateStore | ExecutionEffect::Terminate
        )
    })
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

/// The evaluation of a process whose every turn is one: one block that
/// evaluates and then waits on its list (a continuous driver, `always_comb`,
/// `always_latch`), or the `always @* statement` procedure, which waits
/// first.
fn evaluation<'a>(
    semantic: &IrProcess,
    process: &'a ExecutionProcess,
) -> Option<MemberEvaluation<'a>> {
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
        } => Some(MemberEvaluation {
            reads,
            leading: &[],
            body: &block.operations,
            waits_first: false,
        }),
        ExecutionTerminator::Jump { target: 0 } if semantic.kind() == IrProcessKind::Always => {
            waits_first(&block.operations)
        }
        _ => None,
    }
}

/// The evaluation of an `always @* statement` body: the event control stands
/// first. A statement coverage hit in front of it only counts (a model with
/// the VPI catalog or statement coverage has one), so it does not decide
/// whether the procedure is a member.
fn waits_first(operations: &[IrStmt]) -> Option<MemberEvaluation<'_>> {
    let wait = operations
        .iter()
        .position(|operation| !operation.is_statement_hit())?;
    match operations[wait].unlocated() {
        IrStmt::WaitAny {
            sens,
            refresh: false,
        } => Some(MemberEvaluation {
            reads: sens,
            leading: &operations[..wait],
            body: &operations[wait + 1..],
            waits_first: true,
        }),
        _ => None,
    }
}

/// The storage a member's dependency may name: model storage whose address
/// is fixed for the run. Process and activation storage, `ref` formals and
/// native accesses resolve when a wait arms.
struct StaticStorage<'a> {
    /// The signals, and the alias-visible cells of nets read through alias
    /// views, that a trigger may wait on.
    signals: TriggerStorage<'a>,
    /// C names of the static subroutine locals.
    locals: HashSet<&'a str>,
}

impl<'a> StaticStorage<'a> {
    fn new(ir: &'a IrModel) -> Self {
        let locals = ir
            .funcs
            .iter()
            .flat_map(|function| function.locals.iter().map(|local| local.c_name()))
            .collect();
        Self {
            signals: TriggerStorage::new(ir),
            locals,
        }
    }

    fn holds(&self, ir: &IrModel, dependency: &IrDependency) -> bool {
        match dependency {
            IrDependency::PackedRange { storage, .. } => self.holds(ir, storage),
            IrDependency::Scalar(name) | IrDependency::Real(name) => {
                self.locals.contains(name.as_str()) || self.signals.emits(dependency)
            }
            IrDependency::ArrayElement { array, .. } | IrDependency::ArrayContents(array) => ir
                .arrays
                .get(*array)
                .is_some_and(|array| array.is_model_storage() && !array.sparse()),
            IrDependency::ContainerContents(container)
            | IrDependency::ContainerShape(container) => ir
                .containers
                .get(*container)
                .is_some_and(|container| container.is_global_storage()),
            IrDependency::Object(object) => ir
                .objects
                .get(*object)
                .is_some_and(|object| object.ty.has_change_marker()),
            IrDependency::NativeValue(value) => ir
                .native_values
                .get(*value)
                .is_some_and(|value| !value.activation && value.class_field.is_none()),
            IrDependency::SharedCell { .. }
            | IrDependency::SharedNative { .. }
            | IrDependency::RefFormal { .. }
            | IrDependency::NativeRefFormal { .. }
            | IrDependency::NativeAccess(_) => false,
        }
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

/// The storage name of every plain group with views and the dependency name
/// of each view (`llg_net_alias_N.visible`).
fn plain_group_views(ir: &IrModel) -> Vec<(&str, String)> {
    let mut storage = HashMap::new();
    for signal in &ir.signals {
        if let Some((group, _)) = signal.net_driver() {
            if ir.net_groups.get(group).is_some_and(|group| group.plain) {
                storage.entry(group).or_insert(signal.c_name());
            }
        }
    }
    let mut views = Vec::new();
    if storage.is_empty() {
        return views;
    }
    for (index, signal) in ir.signals.iter().enumerate() {
        let mut groups = signal
            .net_alias()
            .iter()
            .filter_map(|binding| storage.get(&binding.group()).copied())
            .collect::<Vec<_>>();
        groups.sort_unstable();
        groups.dedup();
        for group in groups {
            views.push((group, format!("llg_net_alias_{index}.visible")));
        }
    }
    views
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
        // A plain group publishes into its alias views at each store
        // (`llg_net_store`), so a view's readers follow the group's drivers:
        // an edge from the group's storage to each view of it.
        let views = plain_group_views(ir);
        let mut storage = StorageNodes {
            first: members.len(),
            nodes: HashMap::new(),
        };
        // (from, to), deduplicated below.
        let mut pairs = Vec::new();
        for (group, view) in &views {
            pairs.push((
                storage.node(StorageKey::Named(group)),
                storage.node(StorageKey::Named(view)),
            ));
        }
        // A net-array cell that stores a plain group's value is written by
        // name and read through its array too.
        for (array, net) in ir
            .arrays
            .iter()
            .enumerate()
            .filter_map(|(index, array)| Some((index, array.net.as_ref()?)))
        {
            for (_, signal) in &net.stored {
                pairs.push((
                    storage.node(StorageKey::Named(ir.signals[*signal].c_name())),
                    storage.node(StorageKey::Array(array)),
                ));
            }
        }
        for (member, &index) in members.iter().enumerate() {
            let process = &processes[index];
            let semantic = &ir.processes[process.semantic_process];
            let Some(MemberEvaluation { reads, body, .. }) = evaluation(semantic, process) else {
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

    /// By member: its level, from 0, and the number of levels. A member that
    /// reads nothing a member writes has level 0; any other is one level
    /// above the highest member that writes what it reads. The members of a
    /// loop (a strongly connected component) take consecutive levels in
    /// process order, and what reads the loop lies above all of them.
    fn levels(&self, component: &[u32], components: u32) -> (Vec<u32>, u32) {
        let (starts, grouped) = grouped(component, components);
        // `components` numbers a component after every component it
        // reaches, so the numbers descend along a topological order.
        let mut first = vec![0u32; components as usize];
        let mut level = vec![0u32; self.members];
        let mut levels = 0u32;
        for at in (0..components as usize).rev() {
            let inside = &grouped[starts[at] as usize..starts[at + 1] as usize];
            let mut end = first[at];
            for &node in inside {
                if (node as usize) < self.members {
                    level[node as usize] = end;
                    end += 1;
                }
            }
            levels = levels.max(end);
            for &node in inside {
                for &successor in self.successors(node) {
                    let to = component[successor as usize] as usize;
                    if to != at {
                        first[to] = first[to].max(end);
                    }
                }
            }
        }
        (level, levels)
    }

    /// By member node: the only member node that stores into what it reads,
    /// through storage nodes, else `u32::MAX` (none) or `u32::MAX - 1`
    /// (several, or a loop on the way). Components are visited in
    /// topological order (`components` numbers a component after every
    /// component it reaches), so a node's feeder is final before it passes
    /// it on.
    fn feeders(&self, component: &[u32], components: u32) -> Vec<u32> {
        const NONE: u32 = u32::MAX;
        const SEVERAL: u32 = u32::MAX - 1;
        let (starts, grouped) = grouped(component, components);
        let mut feeder = vec![NONE; self.nodes()];
        for at in (0..components as usize).rev() {
            let inside = &grouped[starts[at] as usize..starts[at + 1] as usize];
            if inside.len() > 1 {
                for &node in inside {
                    feeder[node as usize] = SEVERAL;
                }
            }
            for &node in inside {
                let passed = if (node as usize) < self.members {
                    node
                } else {
                    feeder[node as usize]
                };
                if passed == NONE {
                    continue;
                }
                for &successor in self.successors(node) {
                    let slot = &mut feeder[successor as usize];
                    *slot = match *slot {
                        NONE => passed,
                        same if same == passed => same,
                        _ => SEVERAL,
                    };
                }
            }
        }
        feeder.truncate(self.members);
        for slot in &mut feeder {
            if *slot == SEVERAL {
                *slot = NONE;
            }
        }
        feeder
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
}

/// The nodes of each component, ascending: component `c` holds
/// `grouped[starts[c]..starts[c + 1]]`.
fn grouped(component: &[u32], components: u32) -> (Vec<u32>, Vec<u32>) {
    let mut starts = vec![0u32; components as usize + 1];
    for &of in component {
        starts[of as usize + 1] += 1;
    }
    for at in 0..components as usize {
        starts[at + 1] += starts[at];
    }
    let mut next = starts.clone();
    let mut grouped = vec![0u32; component.len()];
    for (node, &of) in component.iter().enumerate() {
        let slot = &mut next[of as usize];
        grouped[*slot as usize] = node as u32;
        *slot += 1;
    }
    (starts, grouped)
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
        lowered_with(processes, false)
    }

    /// `processes` lowered in a model with or without the VPI catalog.
    fn lowered_with(processes: Vec<IrProcess>, catalog: bool) -> ExecutionModel {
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
        let mut ir = IrModel::from_parts(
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
        ir.vpi_catalog = catalog;
        ExecutionModel::lower(ir).unwrap()
    }

    /// The sole feeder of each of `processes`, in their order.
    fn feeders(processes: Vec<IrProcess>) -> Vec<Option<usize>> {
        let model = lowered(processes);
        model
            .processes()
            .iter()
            .map(|process| model.combinational().sole_feeder(process))
            .collect()
    }

    #[test]
    fn a_member_fed_by_one_member_names_it() {
        // x = a; y = x; z = y, x: y is fed by x's driver alone, z by two.
        assert_eq!(
            feeders(vec![
                driver("px", X, &[A]),
                driver("py", Y, &[X]),
                driver("pz", Z, &[Y, X]),
            ]),
            [None, Some(0), None]
        );
        // A loop feeds nothing it reaches alone: x = y; y = x; z = y.
        assert_eq!(
            feeders(vec![
                driver("px", X, &[Y]),
                driver("py", Y, &[X]),
                driver("pz", Z, &[Y]),
            ]),
            [None, None, None]
        );
        // Neither does a member reading its own output: x = x, a; y = x.
        assert_eq!(
            feeders(vec![driver("px", X, &[X, A]), driver("py", Y, &[X])]),
            [None, None]
        );
    }

    /// The ranks of `processes`, in their order, and the highest rank.
    fn ranks(processes: Vec<IrProcess>) -> (Vec<u32>, u32) {
        ranks_with(processes, false)
    }

    fn ranks_with(processes: Vec<IrProcess>, catalog: bool) -> (Vec<u32>, u32) {
        let model = lowered_with(processes, catalog);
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
        (ranks, order.highest_rank())
    }

    #[test]
    fn a_writer_precedes_its_readers_whatever_the_process_order() {
        // z = y, y = x, x = a, declared from the last level to the first.
        let (ranks, highest) = ranks(vec![
            driver("pz", Z, &[Y]),
            driver("py", Y, &[X, B]),
            driver("px", X, &[A]),
        ]);
        assert_eq!(ranks, [3, 2, 1]);
        assert_eq!(highest, 3);
    }

    #[test]
    fn logic_with_no_path_between_it_shares_a_rank() {
        // x and y both read a, which no member writes; z reads y.
        let (ranks, highest) = ranks(vec![
            driver("px", X, &[A]),
            driver("pz", Z, &[Y]),
            driver("py", Y, &[A]),
        ]);
        assert_eq!(ranks, [1, 2, 1]);
        assert_eq!(highest, 2);
    }

    #[test]
    fn a_loop_keeps_its_members_in_process_order_before_the_logic_behind_it() {
        // x = y and y = x form a loop that z = y reads.
        let (ranks, highest) = ranks(vec![
            driver("pz", Z, &[Y]),
            driver("px", X, &[Y]),
            driver("py", Y, &[X]),
        ]);
        assert_eq!(ranks, [3, 1, 2]);
        assert_eq!(highest, 3);
    }

    #[test]
    fn a_process_with_another_effect_or_shape_is_no_member() {
        let sens = || IrShape::SensLoop {
            reads: sensitive_to(&[A]),
        };
        let (ranks, highest) = ranks(vec![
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
        assert_eq!(highest, 1);
    }

    #[test]
    fn a_procedure_of_a_model_with_the_vpi_catalog_is_no_member() {
        let sens = || IrShape::SensLoop {
            reads: sensitive_to(&[A]),
        };
        let processes = || {
            vec![
                driver("px", X, &[A]),
                // always_comb y = a;
                procedure(
                    "comb",
                    IrProcessKind::Comb,
                    sens(),
                    vec![assign(Y, A, false)],
                ),
            ]
        };
        assert_eq!(ranks_with(processes(), false).0, [1, 1]);
        // The continuous driver stays a member: no VPI thread runs it.
        assert_eq!(ranks_with(processes(), true).0, [1, 0]);
    }

    #[test]
    fn a_dependency_on_storage_resolved_when_the_wait_arms_is_no_member() {
        let model = lowered(vec![driver("px", X, &[A])]);
        let ir = model.ir();
        let storage = StaticStorage::new(ir);
        let a = || IrDependency::scalar("a");
        assert!(storage.holds(ir, &a()));
        // A packed range of model storage stays put.
        assert!(storage.holds(
            ir,
            &IrDependency::PackedRange {
                storage: Box::new(a()),
                lsb: 0,
                width: 1,
            }
        ));
        // Storage that is not the model's: a process or activation local.
        assert!(!storage.holds(ir, &IrDependency::scalar("local")));
        // Selected when the wait arms: a virtual-interface member, a `ref`
        // formal, a fork-shared cell.
        for resolved in [
            IrDependency::NativeAccess("vif.a".to_owned()),
            IrDependency::RefFormal {
                index: 0,
                real: false,
            },
            IrDependency::SharedCell {
                local: "a".to_owned(),
                real: false,
            },
        ] {
            assert!(!storage.holds(ir, &resolved), "{resolved:?}");
        }
        // Storage the model does not have.
        assert!(!storage.holds(ir, &IrDependency::ArrayContents(0)));
        assert!(!storage.holds(ir, &IrDependency::ContainerContents(0)));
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

    #[test]
    fn statement_hits_do_not_hide_the_wait_of_always_at_star() {
        use crate::sim::ir::IrCoverageStmt;
        let hit = |entity| IrStmt::Coverage(Box::new(IrCoverageStmt::StatementHit { entity }));
        let wait = IrStmt::WaitAny {
            sens: sensitive_to(&[A]),
            refresh: false,
        };
        // always @* x = a; with a counter on the event control and on the
        // assignment: the evaluation is the assignment and its counter.
        let counted = [hit(0), wait.clone(), hit(1), assign(X, A, false)];
        let evaluation = waits_first(&counted).expect("the wait comes first");
        assert_eq!(evaluation.reads, sensitive_to(&[A]).as_slice());
        assert_eq!(evaluation.leading.len(), 1);
        assert_eq!(evaluation.body.len(), 2);
        assert!(evaluation.waits_first);
        // A statement in front of the wait is not a counter.
        assert!(waits_first(&[assign(Y, A, false), hit(0), wait]).is_none());
        assert!(waits_first(&[hit(0)]).is_none());
    }
}
