//! Single-driver nets lowered as plain storage.
//!
//! A `wire`, `tri`, `uwire` or `logic` net whose only driver is one strong,
//! undelayed continuous assignment (or net declaration assignment) to the whole
//! net resolves to that driver's value (IEEE 1800-2009 6.6.1, Table 6-2 with
//! one driver). Such a net gets no resolved group: it keeps its own storage,
//! its continuous assignment stores into it like a variable, and its readers and
//! aliasing port sinks (A21-D2) read that storage. The declaration stays a net,
//! so names, waveforms and diagnostics do not change.
//!
//! The group is kept when a VPI catalog, `--wave-deltas`, a variable-port
//! lowering ([`PlainNets::enabled`]), a force or release, a module path, timing
//! check or SDF, a delay, a drive strength, a select or concatenation target, or
//! a second driver site needs the net's group. A strength reader that also names
//! a resolved bit (T1-D8), a constant driver with z bits (T0-D4), and a
//! non-continuous lvalue are found only while the model lowers; the model is
//! then lowered again with the net kept (`lowering.rs`, `lower_model_retrying`).
//!
//! A net driven in parts, or joined to port formals bit by bit, keeps its group
//! here; `lowering/plain_groups.rs` drops its driver slots once every bit has
//! one driver (SB-D6).

use super::port_sinks::PortSink;
use super::*;

/// What the force and release statements name among the standalone nets
/// and port sinks of a design ([`Codegen::forced_nets`]).
#[derive(Default)]
pub(super) struct ForcedNets {
    /// The nets a force or release names.
    pub(super) named: HashSet<NodeId>,
    /// Some force or release names a target not known statically.
    pub(super) all: bool,
    /// The sources a named port sink's chain of sinks reaches.
    sources: HashSet<NodeId>,
}

impl ForcedNets {
    /// Whether a force or release can reach `net` as a plain net: by its
    /// own name or through a port sink that would alias it.
    pub(super) fn reaches(&self, net: NodeId) -> bool {
        self.all || self.named.contains(&net) || self.sources.contains(&net)
    }
}

/// The nets of one lowering kept as plain storage (module docs).
#[derive(Default)]
pub(in crate::sim::codegen::lowering) struct PlainNets {
    /// This lowering may keep nets as plain storage.
    pub(in crate::sim::codegen::lowering) enabled: bool,
    /// Nets an earlier lowering found must keep their group.
    pub(in crate::sim::codegen::lowering) excluded: HashSet<NodeId>,
    /// By IR signal: the net and the target node of its continuous
    /// assignment.
    by_signal: HashMap<usize, (NodeId, NodeId)>,
    /// By continuous assignment target node: the net.
    by_target: HashMap<NodeId, NodeId>,
    /// Plain nets this lowering found must keep their group.
    found: HashSet<NodeId>,
}

impl PlainNets {
    /// Whether IR signal `signal` is a plain net's storage.
    pub(in crate::sim::codegen::lowering) fn contains(&self, signal: usize) -> bool {
        self.by_signal.contains_key(&signal)
    }

    /// Whether this lowering keeps any net as plain storage.
    pub(in crate::sim::codegen::lowering) fn any(&self) -> bool {
        !self.by_signal.is_empty()
    }
}

impl Codegen<'_> {
    /// The target node of the continuous assignment of `net` when the net
    /// can be plain storage: its one driver site is a strong, undelayed
    /// continuous assignment to the whole net through its name, and the
    /// net has no delay of its own and is not real. `specify` holds the
    /// instances with module paths or timing checks.
    pub(super) fn plain_net_target(
        &self,
        net: NodeId,
        sites: &DriverSites,
        specify: &HashSet<NodeId>,
    ) -> Option<NodeId> {
        if self.plain_nets.excluded.contains(&net) {
            return None;
        }
        let [(site, (6, 6))] = sites.as_slice() else {
            return None;
        };
        if !matches!(self.kind(*site), NodeKind::ContAssign { delay: None, .. }) {
            return None;
        }
        let target = self.node(*site).children.first().copied()?;
        let names_net = target == net
            || matches!(
                self.kind(target),
                NodeKind::Expr(ExprKind::Ref { target: Some(declared) }) if *declared == net
            );
        if !names_net
            || self.db.net_delay(net).is_some()
            || self.sig_globals.get(&net).is_none_or(|info| info.real)
            || self
                .owning_inst(net)
                .is_some_and(|instance| specify.contains(&instance))
        {
            return None;
        }
        Some(target)
    }

    /// The force and release statements' view of the standalone nets
    /// `targets` and the port sinks `sinks` (one walk for both users).
    pub(super) fn forced_nets(
        &self,
        targets: &HashSet<NodeId>,
        sinks: &HashMap<NodeId, PortSink>,
        nodes: &[NodeId],
    ) -> ForcedNets {
        let mut forced = ForcedNets::default();
        for id in nodes {
            let lhs = match self.kind(*id) {
                NodeKind::Stmt(StmtKind::Force { lhs, .. } | StmtKind::Release { lhs }) => *lhs,
                _ => continue,
            };
            if !self.names_targets(lhs, targets, &mut forced.named) {
                forced.all = true;
            }
        }
        // A force on a sink merged with a source net forces the source under
        // both names (A21-D2): the sources its chain of sinks reaches count.
        for named in &forced.named {
            let mut current = *named;
            for _ in 0..=sinks.len() {
                let Some(sink) = sinks.get(&current) else {
                    break;
                };
                current = sink.source;
                forced.sources.insert(current);
            }
        }
        forced
    }

    /// Keep `net` as plain storage written by the continuous assignment
    /// whose target node is `target`.
    pub(super) fn keep_plain_net(&mut self, net: NodeId, target: NodeId) {
        if let Some(info) = self.sig_globals.get(&net) {
            self.plain_nets.by_signal.insert(info.ir, (net, target));
            self.plain_nets.by_target.insert(target, net);
        }
    }

    /// The plain net whose storage IR signal `signal` is or aliases.
    fn plain_net_of(&self, signal: usize) -> Option<(NodeId, NodeId)> {
        let storage = self.model.signals.get(signal)?.alias.unwrap_or(signal);
        self.plain_nets.by_signal.get(&storage).copied()
    }

    /// Record the plain nets `lowered`, the lvalue lowered from node
    /// `target`, writes when `target` is not their own continuous
    /// assignment's target (module docs).
    pub(in crate::sim::codegen::lowering) fn note_plain_net_lvalue(
        &mut self,
        target: NodeId,
        lowered: &IrLhs,
    ) {
        let mut signals = Vec::new();
        let mut arrays = Vec::new();
        crate::sim::ir::lhs_signals(lowered, &mut signals, &mut arrays);
        for signal in signals {
            if let Some((net, own)) = self.plain_net_of(signal) {
                if own != target {
                    self.plain_nets.found.insert(net);
                }
            }
        }
    }

    /// Record the plain net that the continuous assignment target `target`
    /// names when its lowered right-hand side `value` is a constant with z
    /// bits (decision T0-D4: those bits start z).
    pub(in super::super) fn note_plain_net_constant(&mut self, target: NodeId, value: &IrExpr) {
        let Some(net) = self.plain_nets.by_target.get(&target).copied() else {
            return;
        };
        if super::super::super::net_delay_layout::constant_has_z_bits(value) {
            self.plain_nets.found.insert(net);
        }
    }

    /// Record the plain nets among the bits of a strength reader's
    /// expression when it needs every bit resolved: `accept` admits the
    /// electrical bits of its other bits, all of which are resolved net bits
    /// (a `%v` admits any, a varying strength view one whose strength can
    /// change). Plain bits would drop the expression to value-only
    /// formatting.
    pub(in super::super) fn note_plain_net_strength(
        &mut self,
        bits: &[AliasBit],
        accept: impl Fn(&Self, &[(usize, u32)]) -> bool,
    ) {
        let mut plain = Vec::new();
        let mut others = Vec::new();
        for bit in bits {
            let net = match *bit {
                AliasBit::Net { net, .. } => self
                    .sig_globals
                    .get(&net)
                    .and_then(|info| self.plain_net_of(info.ir))
                    .map(|(net, _)| net),
                AliasBit::Array { .. } => None,
            };
            match net {
                Some(net) => plain.push(net),
                None => match self.electrical_bit(*bit) {
                    Some(electrical) => others.push(electrical),
                    None => return,
                },
            }
        }
        if !plain.is_empty() && accept(self, &others) {
            self.plain_nets.found.extend(plain);
        }
    }

    /// The plain nets this lowering found must keep their group, in node
    /// order.
    pub(in crate::sim::codegen::lowering) fn plain_net_retries(&self) -> Vec<NodeId> {
        let mut nets = self.plain_nets.found.iter().copied().collect::<Vec<_>>();
        nets.sort_unstable_by_key(|net| net.index());
        nets
    }
}
