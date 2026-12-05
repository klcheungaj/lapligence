//! Nets.

use super::super::packed_geometry::PackedSelectDim;
use super::net_collapse::NetPoint;
use super::*;

mod global_index;
mod plain_nets;
pub(in crate::sim::codegen::lowering) use plain_nets::PlainNets;
mod port_merges;
mod port_sinks;
#[cfg(test)]
mod tests;
mod writer_index;
use writer_index::NetWriterIndex;

/// The logical MSB-to-LSB bits of one alias lvalue.
///
/// A whole-net operand stays lazy: a constant bit or part select of a wide
/// net reads only the selected positions instead of materializing every bit
/// of the net per selection, which made per-bit continuous assignments to an
/// N-bit net cost O(N) each.
enum AliasBitView {
    Bits(Vec<AliasBit>),
    /// Position `p < width` is `alias_bit(net, left + p * step)`. Construction
    /// proves every such label resolves (see [`Codegen::whole_net_alias_bits`]).
    WholeNet {
        net: NodeId,
        left: i128,
        step: i128,
        width: u32,
    },
}

// Counts `alias_bit` resolutions so tests can prove per-assignment alias work
// does not grow with the width of the selected net.
#[cfg(test)]
thread_local! {
    static ALIAS_BIT_RESOLUTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The structural driver sites of one net and their (strength0, strength1).
type DriverSites = Vec<(NodeId, (u8, u8))>;

/// How the bits of one continuous-assignment target meet net alias views
/// ([`Codegen::continuous_alias_target`]).
#[derive(Debug, PartialEq)]
pub(super) enum AliasTarget {
    /// No bit is an alias bit: the ordinary lvalue path writes it.
    Plain,
    /// Every bit drives canonical alias group bits; each binding carries its
    /// MSB-first position in the target value.
    Alias(Vec<(IrNetAliasBinding, u32)>),
    /// A concatenation whose operands, in MSB-to-LSB order, are partly
    /// alias bits and partly ordinary storage (for example an output formal
    /// merged with a select of its actual next to a local net).  Positions
    /// in an operand's bindings are relative to that operand.
    Mixed(Vec<AliasTarget>),
}

impl AliasBitView {
    fn len(&self) -> usize {
        match self {
            Self::Bits(bits) => bits.len(),
            Self::WholeNet { width, .. } => usize::try_from(*width).unwrap_or(usize::MAX),
        }
    }
}

impl<'a> Codegen<'a> {
    // ── Collapsed inout-net groups ────────────────────────────────────────

    /// Collapse inout-port net pairs (parent high connection + child low
    /// connection) into one resolved simulated net per connected set
    /// (LRM §23.3.3.7), run after [`collect_design`](Self::collect_design)
    /// and before any emission.
    ///
    /// Every grouped member's `SignalInfo` is redirected to the shared
    /// `llg_net_t`'s `resolved` cell and tagged with its driver slot, so
    /// reads/writes/sensitivity all use the resolution cell automatically.
    /// Groups with anything the runtime cannot resolve (non-net members,
    /// mixed widths, unsupported net types, dynamic/NBA/task-actual writes)
    /// reject code generation rather than disconnecting the net group.
    /// Member slots of a bit-level alias group count as silent
    /// (`IrNetGroup::silent_slots`) only while every view that reads the
    /// group is a one-run view of it alone: the group's publication is then
    /// the one change of each such view, as the update of the source's own
    /// net was before a merge. A view that spans several groups (or a
    /// net-array cell) keeps the deferral of all of them, so the drivers of
    /// one pass still change it once.
    fn keep_deferral_for_spanning_views(
        &mut self,
        first_group: usize,
        array_bindings: &HashMap<(usize, u64), Vec<IrNetAliasBinding>>,
    ) {
        let mut spanning = HashSet::new();
        for signal in &self.model.signals {
            if !signal.net_alias.is_empty() && signal.net_view_part().is_none() {
                spanning.extend(signal.net_alias.iter().map(|binding| binding.group));
            }
        }
        for bindings in array_bindings.values() {
            spanning.extend(bindings.iter().map(|binding| binding.group));
        }
        for (index, group) in self
            .model
            .net_groups
            .iter_mut()
            .enumerate()
            .skip(first_group)
        {
            if spanning.contains(&index) {
                group.silent_slots = 0;
            }
        }
    }

    /// The propagation delay of the net group `group` (None for a net that
    /// gets no group because it never transitions). A runtime-valued delay
    /// (SystemVerilog, IEEE 1800-2009 28.16.1) is registered for an updater
    /// process and starts at zero; it must be the group's only declared delay.
    /// Among the first `aliased` members (alias-statement members, in their
    /// order of first appearance) the first declared delay wins (decision
    /// S2-D8); any other member with a different delay is rejected.
    pub(super) fn net_propagation_delay_for_members(
        &mut self,
        members: &[NodeId],
        aliased: usize,
        shown: &str,
        group: Option<usize>,
    ) -> Result<Option<crate::sim::ir::IrTransitionDelay>, String> {
        let mut selected: Option<(usize, crate::sim::ir::IrTransitionDelay)> = None;
        let mut runtime = None;
        let mut declared = 0usize;
        for (index, &member) in members.iter().enumerate() {
            let Some(delay) = self.db.net_delay(member) else {
                continue;
            };
            declared += 1;
            let previous_inst = self.inst;
            if let Some(instance) = self.owning_inst(member) {
                self.inst = instance;
            }
            let result = if self.driver_delay_is_runtime(delay) {
                let path = self.scope_path_of(self.inst);
                self.driver_delay(&path, member, delay).map(|_| {
                    runtime = Some((member, delay));
                    None
                })
            } else {
                self.driver_delay_ticks(member, delay).map(Some)
            };
            self.inst = previous_inst;
            let Some(converted) = result.map_err(|error| {
                self.locate_error(
                    member,
                    format!("net propagation delay for `{shown}`: {error}"),
                )
            })?
            else {
                continue;
            };
            if let Some((first, existing)) = selected {
                if existing != converted && !(first < aliased && index < aliased) {
                    return Err(self.locate_error(
                        member,
                        format!(
                            "net propagation delay for `{shown}` has conflicting member delays"
                        ),
                    ));
                }
            } else {
                selected = Some((index, converted));
            }
        }
        if let Some((member, delay)) = runtime {
            if declared > 1 {
                return Err(self.locate_error(
                    member,
                    format!(
                        "net propagation delay for `{shown}` combines a runtime-valued delay with \
                     another declared net delay"
                    ),
                ));
            }
            let Some(group) = group else {
                return Ok(None);
            };
            self.runtime_net_delays.push((group, member, delay));
            return Ok(Some(crate::sim::ir::IrTransitionDelay::uniform(0)));
        }
        Ok(selected.map(|(_, delay)| delay))
    }

    /// One process per runtime-valued net delay that stores the delay in
    /// its net, evaluated at time zero before any driver and again whenever
    /// a delay operand changes; each later net value change uses the delay
    /// current at that time (decision S2-D9).
    pub(in super::super) fn emit_runtime_net_delay_updaters(&mut self) -> Result<(), String> {
        for (group, member, delay) in std::mem::take(&mut self.runtime_net_delays) {
            let previous_inst = self.inst;
            if let Some(instance) = self.owning_inst(member) {
                self.inst = instance;
            }
            let path = self.scope_path_of(self.inst);
            let lowered = self.driver_delay(&path, member, delay);
            let mut reads = Vec::new();
            let values = match delay {
                DriverDelay::Single(value) => vec![value],
                DriverDelay::RiseFall(rise, fall) => vec![rise, fall],
                DriverDelay::RiseFallTurnOff(rise, fall, turn_off) => vec![rise, fall, turn_off],
            };
            let mut read_error = None;
            for value in values {
                match self.collect_read_signals(&path, value) {
                    Ok(signals) => reads.extend(signals),
                    Err(error) => read_error = Some(error),
                }
            }
            self.inst = previous_inst;
            let location = format!(
                "{}:{}:{}",
                self.node(member).file.as_deref().unwrap_or("<unknown>"),
                self.node(member).line,
                self.node(member).col,
            );
            if let Some(error) = read_error {
                return Err(format!("net propagation delay at {location}: {error}"));
            }
            let IrInertialDelay::Runtime(delay) =
                lowered.map_err(|error| format!("net propagation delay at {location}: {error}"))?
            else {
                return Err(format!(
                    "net propagation delay at {location} lost its runtime value"
                ));
            };
            reads.sort_by_key(|dependency| self.dependency_sort_key(dependency));
            reads.dedup();
            let shape = if reads.is_empty() {
                IrShape::RunOnce
            } else {
                IrShape::SensLoop { reads }
            };
            if let Some(net) = self.model.net_groups.get_mut(group) {
                net.runtime_delay = true;
            }
            let name = self.new_fn_name(&path, "net_delay");
            let origin = self.origin(member);
            self.model.processes.push(IrProcess::new_with_origin(
                name,
                format!("{}.net_delay", self.source_path(&path)),
                shape,
                Vec::new(),
                vec![IrStmt::SetNetDelay { group, delay }],
                origin,
            ));
        }
        Ok(())
    }

    pub(super) fn alias_error(&self, alias: NodeId, message: &str) -> String {
        self.locate_error(
            alias,
            format!("net alias `{}` {message}", self.display_name(alias)),
        )
    }

    fn alias_base_net(&self, alias: NodeId, expression: NodeId) -> Result<NodeId, String> {
        match self.kind(expression) {
            NodeKind::Net { .. } => Ok(expression),
            NodeKind::Expr(ExprKind::Ref {
                target: Some(target),
            }) => self.alias_base_net(alias, *target),
            NodeKind::Expr(ExprKind::HierPath { .. }) => self
                .hier_path_signal(expression)
                .and_then(|info| self.sig_global_for_ir(info.ir))
                .ok_or_else(|| self.alias_error(alias, "has an unresolved hierarchical net")),
            NodeKind::Expr(ExprKind::Cast { operand, .. }) => self.alias_base_net(alias, *operand),
            NodeKind::Expr(ExprKind::Ref { target: None }) => {
                Err(self.alias_error(alias, "has an unresolved net expression"))
            }
            _ => Err(self.alias_error(alias, "does not reference a plain net")),
        }
    }

    fn alias_signal_target(&self, info: &SignalInfo) -> Option<NodeId> {
        self.sig_global_for_ir(info.ir)
    }

    fn alias_signal_bits(
        &self,
        alias: NodeId,
        info: &SignalInfo,
        lsb: u32,
        width: u32,
    ) -> Result<Vec<AliasBit>, String> {
        let net = self.alias_signal_target(info).ok_or_else(|| {
            self.alias_error(alias, "has a packed projection without a net target")
        })?;
        let end = lsb.checked_add(width.saturating_sub(1)).ok_or_else(|| {
            self.alias_error(alias, "has a packed projection wider than the runtime")
        })?;
        let signal_width = self
            .signal_of(net)
            .map(|signal| signal.width)
            .ok_or_else(|| self.alias_error(alias, "has a packed projection without storage"))?;
        if end >= signal_width {
            return Err(self.alias_error(alias, "has a packed projection outside its net"));
        }
        Ok((0..width)
            .rev()
            .map(|offset| AliasBit::Net {
                net,
                bit: lsb + offset,
            })
            .collect())
    }

    fn alias_bit(&self, alias: NodeId, net: NodeId, label: i128) -> Result<AliasBit, String> {
        #[cfg(test)]
        ALIAS_BIT_RESOLUTIONS.with(|count| count.set(count.get() + 1));
        let bit = self
            .packed_relative_bound(net, label)?
            .try_into()
            .map_err(|_| {
                self.alias_error(alias, "has a packed bit index outside the runtime range")
            })?;
        let width = match self.kind(net) {
            NodeKind::Net { ty, .. } => self
                .signal_of(net)
                .map_or(ty.width.unwrap_or(1), |signal| signal.width),
            _ => return Err(self.alias_error(alias, "does not reference a plain net")),
        };
        if bit >= width {
            return Err(self.alias_error(alias, "has a packed bit index outside its net"));
        }
        Ok(AliasBit::Net { net, bit })
    }

    fn alias_array_selection_bits(
        &self,
        alias: NodeId,
        expression: NodeId,
    ) -> Result<Option<Vec<AliasBit>>, String> {
        if self.array_net_endpoint(expression).is_none() {
            return Ok(None);
        }
        let ((array, element), bits) = self
            .array_net_selection(expression)?
            .ok_or_else(|| self.alias_error(alias, "has an unsupported net-array projection"))?;
        let owner = self
            .array_globals
            .sorted_keys()
            .into_iter()
            .find(|owner| self.array_globals[owner].ir == array)
            .ok_or_else(|| {
                self.alias_error(alias, "has a net-array projection without an owner")
            })?;
        Ok(Some(
            bits.into_iter()
                .map(|bit| AliasBit::Array {
                    owner,
                    element,
                    bit,
                })
                .collect(),
        ))
    }

    fn packed_logical_slot(
        &self,
        range: crate::core::db::PackedRange,
        label: i128,
    ) -> Result<usize, String> {
        let low = range.left.min(range.right);
        let high = range.left.max(range.right);
        if !(low..=high).contains(&label) {
            return Err(format!(
                "packed select bound {label} is outside range [{}:{}]",
                range.left, range.right
            ));
        }
        let slot = if range.left >= range.right {
            range.left - label
        } else {
            label - range.left
        };
        usize::try_from(slot).map_err(|_| "packed select slot overflows".into())
    }

    /// The bits of the outer-dimension elements `labels` of `base`, in
    /// MSB-to-LSB order. Each element covers `stride` adjacent bits of the
    /// base view, so `w[3:2]` of `wire [3:0][7:0] w` names 16 bits.
    fn alias_packed_element_bits(
        &self,
        alias: NodeId,
        base: NodeId,
        labels: impl Iterator<Item = Option<i128>>,
        outside: &str,
    ) -> Result<Option<Vec<AliasBit>>, String> {
        let Some(range) = self
            .packed_ranges_for_base(base)
            .and_then(|ranges| ranges.first().copied())
        else {
            return Ok(None);
        };
        let bits = self.alias_expression_bit_view(alias, base)?;
        let view_width = u32::try_from(bits.len()).map_err(|_| {
            self.alias_error(alias, "has a packed projection wider than the runtime")
        })?;
        let dim = PackedSelectDim::new(view_width, Some(range))
            .map_err(|error| self.alias_error(alias, &error))?;
        let stride = usize::try_from(dim.stride)
            .map_err(|_| self.alias_error(alias, "has an overflowing packed projection"))?;
        let mut result = Vec::new();
        for label in labels {
            let label = label
                .ok_or_else(|| self.alias_error(alias, "has an overflowing packed selection"))?;
            let slot = self.packed_logical_slot(range, label)?;
            result.try_reserve(stride).map_err(|_| {
                self.alias_error(alias, "cannot allocate a packed selection projection")
            })?;
            for bit in 0..stride {
                let position = slot
                    .checked_mul(stride)
                    .and_then(|position| position.checked_add(bit))
                    .ok_or_else(|| self.alias_error(alias, outside))?;
                result.push(
                    self.alias_view_bit(alias, &bits, position)?
                        .ok_or_else(|| self.alias_error(alias, outside))?,
                );
            }
        }
        Ok(Some(result))
    }

    fn alias_packed_range_bits(
        &self,
        alias: NodeId,
        base: NodeId,
        left: i128,
        right: i128,
    ) -> Result<Option<Vec<AliasBit>>, String> {
        let step = if left <= right { 1 } else { -1 };
        let count = left
            .abs_diff(right)
            .checked_add(1)
            .ok_or_else(|| self.alias_error(alias, "has an overflowing part-select"))?;
        self.alias_packed_element_bits(
            alias,
            base,
            (0..count).map(|offset| {
                i128::try_from(offset)
                    .ok()
                    .and_then(|offset| left.checked_add(offset * step))
            }),
            "has a packed part-select outside its net",
        )
    }

    fn alias_packed_indexed_bits(
        &self,
        alias: NodeId,
        base: NodeId,
        base_expr: NodeId,
        width_expr: NodeId,
        neg: bool,
    ) -> Result<Option<Vec<AliasBit>>, String> {
        let Some(range) = self
            .packed_ranges_for_base(base)
            .and_then(|ranges| ranges.first().copied())
        else {
            return Ok(None);
        };
        let width = self.eval_bound_i128(width_expr)?;
        let width = u32::try_from(width)
            .ok()
            .filter(|width| *width != 0)
            .ok_or_else(|| self.alias_error(alias, "has an invalid indexed part-select width"))?;
        let start = self.eval_bound_i128(base_expr)?;
        let span = i128::from(width - 1);
        // Return MSB-to-LSB order, not the direction in which the interval
        // was specified. For [0:N], [base -: W] is [base-W+1 : base].
        let ascending = range.left < range.right;
        let (start, step) = match (ascending, neg) {
            (true, true) => (start.checked_sub(span), 1),
            (false, false) => (start.checked_add(span), -1),
            (true, false) => (Some(start), 1),
            (false, true) => (Some(start), -1),
        };
        let start = start
            .ok_or_else(|| self.alias_error(alias, "has an overflowing indexed part-select"))?;
        self.alias_packed_element_bits(
            alias,
            base,
            (0..i128::from(width)).map(|offset| start.checked_add(offset * step)),
            "has an indexed part-select outside its net",
        )
    }

    fn alias_packed_projection_bits(
        &self,
        alias: NodeId,
        expression: NodeId,
    ) -> Result<Option<Vec<AliasBit>>, String> {
        match self.kind(expression) {
            NodeKind::Expr(ExprKind::HierPath { .. }) => {
                let Some((info, member)) = self.packed_member_info(expression) else {
                    return Ok(None);
                };
                Ok(Some(self.alias_signal_bits(
                    alias,
                    &info,
                    member.lsb,
                    member.width,
                )?))
            }
            NodeKind::Expr(ExprKind::ArraySelect { base, indices }) => {
                if let Some((info, _member, lsb, width)) =
                    self.packed_member_select_info(*base, indices)?
                {
                    return Ok(Some(self.alias_signal_bits(alias, &info, lsb, width)?));
                }
                if let Some((info, lsb, width)) = self.packed_select_info(*base, indices)? {
                    return Ok(Some(self.alias_signal_bits(alias, &info, lsb, width)?));
                }
                Ok(None)
            }
            NodeKind::Expr(ExprKind::BitSelect { base, index }) => {
                if let Some((info, _member, lsb, width)) =
                    self.packed_member_select_info(*base, &[*index])?
                {
                    return Ok(Some(self.alias_signal_bits(alias, &info, lsb, width)?));
                }
                if let Some((info, lsb, width)) = self.packed_select_info(*base, &[*index])? {
                    return Ok(Some(self.alias_signal_bits(alias, &info, lsb, width)?));
                }
                let index = self.eval_bound_i128(*index)?;
                let bits = self.alias_packed_range_bits(alias, *base, index, index)?;
                if bits.is_some() {
                    return Ok(bits);
                }
                if self.packed_ranges_for_base(*base).is_some() {
                    return Err(self.alias_error(alias, "has an unsupported packed bit projection"));
                }
                Ok(None)
            }
            NodeKind::Expr(ExprKind::PartSelect { base, left, right }) => {
                if let Some((info, _member, lsb, width)) = self.packed_member_range_info(
                    *base,
                    self.eval_bound_i128(*left)?,
                    self.eval_bound_i128(*right)?,
                )? {
                    return Ok(Some(self.alias_signal_bits(alias, &info, lsb, width)?));
                }
                let bits = self.alias_packed_range_bits(
                    alias,
                    *base,
                    self.eval_bound_i128(*left)?,
                    self.eval_bound_i128(*right)?,
                )?;
                if bits.is_some() {
                    return Ok(bits);
                }
                if self.packed_ranges_for_base(*base).is_some() {
                    return Err(self.alias_error(alias, "has an unsupported packed part-select"));
                }
                Ok(None)
            }
            NodeKind::Expr(ExprKind::IndexedPartSelect {
                base,
                base_expr,
                width_expr,
                neg,
            }) => self.alias_packed_indexed_bits(alias, *base, *base_expr, *width_expr, *neg),
            _ => Ok(None),
        }
    }

    /// Flatten one legal alias lvalue to its logical MSB-to-LSB bit order.
    /// The order is the same order used by Slang when pairing alias ranges,
    /// so concatenated and selected expressions can share the same canonical
    /// bit union-find as whole-net aliases.
    pub(super) fn alias_expression_bits(
        &self,
        alias: NodeId,
        expression: NodeId,
    ) -> Result<Vec<AliasBit>, String> {
        match self.alias_expression_bit_view(alias, expression)? {
            AliasBitView::Bits(bits) => Ok(bits),
            AliasBitView::WholeNet {
                net,
                left,
                step,
                width,
            } => (0..width)
                .map(|offset| self.alias_bit(alias, net, left + i128::from(offset) * step))
                .collect(),
        }
    }

    /// Bit `position` of an alias bit view, or `None` past its end.
    fn alias_view_bit(
        &self,
        alias: NodeId,
        bits: &AliasBitView,
        position: usize,
    ) -> Result<Option<AliasBit>, String> {
        match bits {
            AliasBitView::Bits(bits) => Ok(bits.get(position).copied()),
            AliasBitView::WholeNet {
                net,
                left,
                step,
                width,
            } => match u32::try_from(position) {
                Ok(offset) if offset < *width => self
                    .alias_bit(alias, *net, left + i128::from(offset) * step)
                    .map(Some),
                _ => Ok(None),
            },
        }
    }

    /// Lazily describe every bit of a whole net in logical MSB-to-LSB order.
    ///
    /// `alias_bit` maps a label to a bit index that is affine in the label
    /// (slope ±1), and it succeeds exactly when that index, and the
    /// subtraction producing it, lie in an interval. Labels are affine in the
    /// position too, so when the first and last positions resolve, every
    /// position between them resolves. Otherwise the bits are materialized
    /// eagerly so the first failing position reports the same error as before.
    fn whole_net_alias_bits(
        &self,
        alias: NodeId,
        net: NodeId,
        left: i128,
        step: i128,
        width: u32,
    ) -> Result<AliasBitView, String> {
        let label = |offset: u32| left + i128::from(offset) * step;
        let ends_resolve = width == 0
            || (self.alias_bit(alias, net, label(0)).is_ok()
                && self.alias_bit(alias, net, label(width - 1)).is_ok());
        if ends_resolve {
            return Ok(AliasBitView::WholeNet {
                net,
                left,
                step,
                width,
            });
        }
        (0..width)
            .map(|offset| self.alias_bit(alias, net, label(offset)))
            .collect::<Result<Vec<_>, _>>()
            .map(AliasBitView::Bits)
    }

    /// [`alias_expression_bits`](Self::alias_expression_bits) without
    /// materializing whole-net operands.
    fn alias_expression_bit_view(
        &self,
        alias: NodeId,
        expression: NodeId,
    ) -> Result<AliasBitView, String> {
        if let Some(bits) = self.alias_array_selection_bits(alias, expression)? {
            return Ok(AliasBitView::Bits(bits));
        }
        if let Some(bits) = self.alias_packed_projection_bits(alias, expression)? {
            return Ok(AliasBitView::Bits(bits));
        }
        let aggregate_path = self.unpacked_path_for_expr(expression).or_else(|| {
            self.unpacked_aggregate_info(expression)
                .map(|(root, _)| (root, Vec::new()))
        });
        if let Some((net, path)) =
            aggregate_path.filter(|(root, _)| matches!(self.kind(*root), NodeKind::Net { .. }))
        {
            let descriptor = self
                .query_descriptor(net)
                .ok_or("aggregate net alias has no type")?;
            let (member, offset) = super::fixed_values::fixed_path_descriptor(descriptor, &path)
                .ok_or("aggregate net alias has no selected member")?;
            let width =
                Self::fixed_descriptor_width(&member).ok_or("aggregate net alias has no width")?;
            let net = self.alias_base_net(alias, net)?;
            return Ok(AliasBitView::Bits(
                (0..width)
                    .rev()
                    .map(|bit| AliasBit::Net {
                        net,
                        bit: offset + bit,
                    })
                    .collect(),
            ));
        }
        match self.kind(expression) {
            NodeKind::Net { .. }
            | NodeKind::Expr(ExprKind::Ref { .. } | ExprKind::HierPath { .. }) => {
                let net = self.alias_base_net(alias, expression)?;
                let width = match self.kind(net) {
                    NodeKind::Net { ty, .. } => self
                        .signal_of(net)
                        .map_or(ty.width.unwrap_or(1), |signal| signal.width),
                    _ => unreachable!("alias base validated as a net"),
                };
                let (left, right) = self
                    .packed_range_for_base(net)
                    .map(|range| (range.left, range.right))
                    .unwrap_or((i128::from(width - 1), 0));
                let step = if left <= right { 1 } else { -1 };
                self.whole_net_alias_bits(alias, net, left, step, width)
            }
            NodeKind::Expr(ExprKind::BitSelect { base, index }) => {
                let net = self.alias_base_net(alias, *base)?;
                let label = self.eval_bound_i128(*index)?;
                Ok(AliasBitView::Bits(vec![self.alias_bit(alias, net, label)?]))
            }
            NodeKind::Expr(ExprKind::PartSelect { base, left, right }) => {
                let net = self.alias_base_net(alias, *base)?;
                let left = self.eval_bound_i128(*left)?;
                let right = self.eval_bound_i128(*right)?;
                let width = left
                    .abs_diff(right)
                    .checked_add(1)
                    .ok_or_else(|| self.alias_error(alias, "has an overflowing part-select"))?;
                let width = u32::try_from(width).map_err(|_| {
                    self.alias_error(alias, "has a part-select wider than the runtime")
                })?;
                let step = if left <= right { 1 } else { -1 };
                (0..width)
                    .map(|offset| {
                        let label =
                            left.checked_add(i128::from(offset) * step).ok_or_else(|| {
                                self.alias_error(alias, "has an overflowing part-select")
                            })?;
                        self.alias_bit(alias, net, label)
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map(AliasBitView::Bits)
            }
            NodeKind::Expr(ExprKind::IndexedPartSelect {
                base,
                base_expr,
                width_expr,
                neg,
            }) => {
                let net = self.alias_base_net(alias, *base)?;
                let start = self.eval_bound_i128(*base_expr)?;
                let width = self.eval_bound_i128(*width_expr)?;
                let width = u32::try_from(width)
                    .ok()
                    .filter(|width| *width != 0)
                    .ok_or_else(|| {
                        self.alias_error(alias, "has an invalid indexed part-select width")
                    })?;
                let ascending = self.packed_range_ascending(net);
                let (start, step) = if ascending {
                    (start, if *neg { -1 } else { 1 })
                } else {
                    (
                        if *neg {
                            start
                        } else {
                            start
                                .checked_add(i128::from(width.saturating_sub(1)))
                                .ok_or_else(|| {
                                    self.alias_error(
                                        alias,
                                        "has an overflowing indexed part-select",
                                    )
                                })?
                        },
                        -1,
                    )
                };
                (0..width)
                    .map(|offset| {
                        let label =
                            start
                                .checked_add(i128::from(offset) * step)
                                .ok_or_else(|| {
                                    self.alias_error(
                                        alias,
                                        "has an overflowing indexed part-select",
                                    )
                                })?;
                        self.alias_bit(alias, net, label)
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map(AliasBitView::Bits)
            }
            NodeKind::Expr(ExprKind::Operation {
                op: Operation::Concat,
                reordered,
                operands,
                ..
            }) => {
                let mut result = Vec::new();
                let mut operands = operands.clone();
                if *reordered {
                    operands.reverse();
                }
                for operand in operands {
                    result.extend(self.alias_expression_bits(alias, operand)?);
                }
                Ok(AliasBitView::Bits(result))
            }
            NodeKind::Expr(ExprKind::Operation {
                op: Operation::MultiConcat,
                operands,
                ..
            }) => {
                let count = operands
                    .first()
                    .copied()
                    .ok_or_else(|| self.alias_error(alias, "has an empty replication"))?;
                let count = self.eval_bound_i128(count)?;
                let count = usize::try_from(count)
                    .map_err(|_| self.alias_error(alias, "has an invalid replication count"))?;
                let mut pattern = Vec::new();
                for operand in operands.iter().skip(1).copied() {
                    pattern.extend(self.alias_expression_bits(alias, operand)?);
                }
                if pattern.is_empty() {
                    return Err(self.alias_error(alias, "has an empty replication pattern"));
                }
                let total = pattern
                    .len()
                    .checked_mul(count)
                    .ok_or_else(|| self.alias_error(alias, "has an overflowing replication"))?;
                let mut result = Vec::with_capacity(total);
                for _ in 0..count {
                    result.extend(pattern.iter().copied());
                }
                Ok(AliasBitView::Bits(result))
            }
            NodeKind::Expr(ExprKind::Cast { operand, .. }) => {
                self.alias_expression_bit_view(alias, *operand)
            }
            _ => Err(self.alias_error(alias, "contains an unsupported alias lvalue expression")),
        }
    }

    /// Determine whether an expression is rooted in a net that participates in
    /// a true alias. This lets ordinary assignments keep their existing
    /// lowering path while ensuring an unsupported alias lvalue is rejected
    /// instead of silently being treated as a raw signal write.
    fn expression_may_touch_alias(&self, expression: NodeId) -> bool {
        if let Some((array, element)) = self.array_net_endpoint(expression) {
            return self.model.arrays[array]
                .net_elements
                .iter()
                .find_map(|(index, signal)| (*index == element).then_some(*signal))
                .and_then(|signal| self.model.signals.get(signal))
                .is_some_and(|signal| !signal.net_alias.is_empty());
        }
        let signal_is_alias = |net: NodeId| {
            self.sig_globals
                .get(&net)
                .and_then(|info| self.model.signals.get(info.ir))
                .is_some_and(|signal| !signal.net_alias.is_empty())
        };
        match self.kind(expression) {
            NodeKind::Net { .. } => signal_is_alias(expression),
            NodeKind::Expr(ExprKind::Ref { target }) => {
                target.is_some_and(|target| self.expression_may_touch_alias(target))
            }
            NodeKind::Expr(ExprKind::ArraySelect { base, .. }) => {
                self.expression_may_touch_alias(*base)
            }
            NodeKind::Expr(ExprKind::HierPath { .. }) => {
                self.hier_path_signal(expression).is_some_and(|info| {
                    self.model
                        .signals
                        .get(info.ir)
                        .is_some_and(|signal| !signal.net_alias.is_empty())
                })
            }
            NodeKind::Expr(ExprKind::BitSelect { base, .. })
            | NodeKind::Expr(ExprKind::PartSelect { base, .. })
            | NodeKind::Expr(ExprKind::IndexedPartSelect { base, .. }) => {
                self.expression_may_touch_alias(*base)
            }
            NodeKind::Expr(ExprKind::Operation {
                op: Operation::Concat,
                operands,
                ..
            }) => operands
                .iter()
                .any(|operand| self.expression_may_touch_alias(*operand)),
            NodeKind::Expr(ExprKind::Operation {
                op: Operation::MultiConcat,
                operands,
                ..
            }) => operands
                .iter()
                .skip(1)
                .any(|operand| self.expression_may_touch_alias(*operand)),
            NodeKind::Expr(ExprKind::Cast { operand, .. }) => {
                self.expression_may_touch_alias(*operand)
            }
            _ => false,
        }
    }

    /// Return the canonical group binding for every bit of a continuous
    /// assignment LHS when it targets a true-net alias.  A source may name a
    /// whole net, a constant select, or a concatenation of those forms.  The
    /// returned order is the assignment value order (MSB to LSB), matching
    /// [`alias_expression_bits`].
    pub(super) fn alias_lvalue_bindings(
        &self,
        source: NodeId,
        lhs: NodeId,
    ) -> Result<Option<Vec<(IrNetAliasBinding, u32)>>, String> {
        self.alias_lvalue_bindings_unlocated(source, lhs)
            .map_err(|error| self.locate_error(lhs, error))
    }

    /// Classify a continuous-assignment target: like
    /// [`Self::alias_lvalue_bindings`], but a concatenation whose operands
    /// are partly alias bits and partly ordinary nets or variables is
    /// [`AliasTarget::Mixed`] instead of an error, so the caller can drive
    /// each operand through its own path (IEEE 1800-2009 Table 10-1 admits any
    /// such net or variable concatenation as the target).  Only a
    /// concatenation that may touch an alias is split, so every other
    /// target keeps the one-pass classification.
    pub(super) fn continuous_alias_target(
        &self,
        source: NodeId,
        lhs: NodeId,
    ) -> Result<AliasTarget, String> {
        if let NodeKind::Expr(ExprKind::Operation {
            op: Operation::Concat,
            reordered,
            operands,
            ..
        }) = self.kind(lhs)
        {
            if self.expression_may_touch_alias(lhs) {
                let mut operands = operands.clone();
                if *reordered {
                    operands.reverse();
                }
                let targets = operands
                    .into_iter()
                    .map(|operand| self.continuous_alias_target(source, operand))
                    .collect::<Result<Vec<_>, _>>()?;
                let aliased = targets
                    .iter()
                    .any(|target| !matches!(target, AliasTarget::Plain));
                let plain = targets
                    .iter()
                    .any(|target| !matches!(target, AliasTarget::Alias(_)));
                if aliased && plain {
                    return Ok(AliasTarget::Mixed(targets));
                }
            }
        }
        Ok(match self.alias_lvalue_bindings(source, lhs)? {
            Some(bindings) => AliasTarget::Alias(bindings),
            None => AliasTarget::Plain,
        })
    }

    /// [`Self::alias_lvalue_bindings`] before its failure is located.
    fn alias_lvalue_bindings_unlocated(
        &self,
        source: NodeId,
        lhs: NodeId,
    ) -> Result<Option<Vec<(IrNetAliasBinding, u32)>>, String> {
        if let Some((array, element)) = self.array_net_endpoint(lhs) {
            if let Some((_, signal)) = self.model.arrays[array]
                .net_elements
                .iter()
                .find(|(index, _)| *index == element)
            {
                let signal = &self.model.signals[*signal];
                if !signal.net_alias.is_empty() {
                    let (_, bits) = self
                        .array_net_selection(lhs)?
                        .ok_or("net-array selection disappeared")?;
                    let mut result = Vec::new();
                    for (position, bit) in bits.into_iter().enumerate() {
                        let binding = signal
                            .net_alias
                            .iter()
                            .find(|binding| binding.signal_bit == bit)
                            .ok_or("net-array selected bit has no electrical binding")?;
                        result.push((
                            binding.clone(),
                            u32::try_from(position).map_err(|_| "net-array source bit overflow")?,
                        ));
                    }
                    return Ok(Some(result));
                }
            }
        }
        // Whole arrays and selected rows lower to a stream of `ArrayElem`
        // lvalues, so they do not have one endpoint node to inspect.  Expand
        // their cells in the same declared coordinate order as the fixed
        // projection path and route each physical bit through its canonical
        // net alias binding.  The RHS remains one captured value in the
        // caller; this method only records its source-bit mapping.
        if let Some((array, _)) = self.array_net_target_parts(lhs) {
            if array.is_net {
                let elements = self.array_net_target_elements(lhs)?.ok_or_else(|| {
                    format!("{} has no net-array target", self.driver_site_label(source))
                })?;
                let storage = &self.model.arrays[array.ir];
                let mut result = Vec::new();
                let mut rhs_bit = 0u32;
                for element in elements {
                    let signal = storage
                        .net_elements
                        .iter()
                        .find_map(|(index, signal)| (*index == element).then_some(*signal))
                        .ok_or("net-array target cell has no electrical signal")?;
                    self.append_signal_alias_bindings(
                        signal,
                        storage.elem_width,
                        &mut result,
                        &mut rhs_bit,
                    )?;
                }
                if !result.is_empty() {
                    return Ok(Some(result));
                }
            }
        }
        let bits = match self.alias_expression_bits(source, lhs) {
            Ok(bits) => bits,
            // Ordinary variable/net lvalues use the existing lowering path.
            // Only a successfully resolved alias-participating bit needs the
            // special source expansion below.
            Err(error) if self.expression_may_touch_alias(lhs) => return Err(error),
            Err(_) => return Ok(None),
        };
        let mut bindings = Vec::with_capacity(bits.len());
        let mut saw_alias = false;
        let mut saw_plain = false;
        for (rhs_bit, bit) in bits.into_iter().enumerate() {
            let signal_index = match bit {
                AliasBit::Net { net, .. } => self.sig_globals.get(&net).map(|info| info.ir),
                AliasBit::Array { owner, element, .. } => {
                    self.array_globals.get(&owner).and_then(|info| {
                        self.model.arrays[info.ir]
                            .net_elements
                            .iter()
                            .find_map(|(index, signal)| (*index == element).then_some(*signal))
                    })
                }
            };
            let Some(signal_index) = signal_index else {
                saw_plain = true;
                continue;
            };
            let signal = &self.model.signals[signal_index];
            let mapped = signal
                .net_alias
                .iter()
                .filter(|binding| binding.signal_bit == bit.bit())
                .cloned()
                .collect::<Vec<_>>();
            if mapped.is_empty() {
                saw_plain = true;
            } else {
                saw_alias = true;
                bindings.extend(
                    mapped
                        .into_iter()
                        .map(|binding| (binding, u32::try_from(rhs_bit).unwrap_or(u32::MAX))),
                );
            }
        }
        if !saw_alias {
            return Ok(None);
        }
        if saw_plain {
            return Err(self.locate_error(
                source,
                format!(
                    "{} mixes aliased and ordinary net bits",
                    self.driver_site_label(source)
                ),
            ));
        }
        Ok(Some(bindings))
    }

    /// Build one source-specific contribution value for each canonical alias
    /// group touched by a continuous assignment.  Group values contain Z in
    /// untouched canonical bits, so one assignment site cannot accidentally
    /// drive bits selected by another site in the same alias network.
    /// Append a net-bound signal's physical bits in assignment-value order
    /// (MSB first), numbering their RHS bits from `rhs_bit`.
    pub(super) fn append_signal_alias_bindings(
        &self,
        signal: usize,
        width: u32,
        result: &mut Vec<(IrNetAliasBinding, u32)>,
        rhs_bit: &mut u32,
    ) -> Result<(), String> {
        let signal = &self.model.signals[signal];
        if signal.net_alias.is_empty() {
            return Err("net-array target cell has no electrical bindings".into());
        }
        for bit in (0..width).rev() {
            let binding = signal
                .net_alias
                .iter()
                .find(|binding| binding.signal_bit == bit)
                .ok_or("net-array target bit has no electrical binding")?;
            result.push((binding.clone(), *rhs_bit));
            *rhs_bit = rhs_bit
                .checked_add(1)
                .ok_or("net-array source bit index overflow")?;
        }
        Ok(())
    }

    /// The contribution of `source` to each alias group its `bindings`
    /// reach: the group's driver slot as the target and the value from
    /// `rhs`. A source that covers one contiguous, ascending range of a wider
    /// group (a per-bit member or driver of a shared run) writes only that
    /// range of its slot; any other source writes its whole slot, high
    /// impedance where it does not drive.
    pub(super) fn alias_driver_assignments<F: Fn(usize) -> usize>(
        &self,
        source: NodeId,
        bindings: &[(IrNetAliasBinding, u32)],
        rhs: &IrExpr,
        terminal_for_group: F,
    ) -> Result<Vec<(IrLhs, IrExpr)>, String> {
        let target_width = bindings.iter().try_fold(0_u32, |width, (_, rhs_bit)| {
            let bit_width = rhs_bit.checked_add(1).ok_or_else(|| {
                self.locate_error(
                    source,
                    format!(
                        "{} has an alias RHS bit outside its width",
                        self.driver_site_label(source)
                    ),
                )
            })?;
            Ok::<_, String>(width.max(bit_width))
        })?;
        self.alias_driver_assignments_of_width(
            source,
            bindings,
            rhs,
            target_width,
            terminal_for_group,
        )
    }

    /// [`Self::alias_driver_assignments`] for a target `target_width` bits
    /// wide, which may exceed the alias positions when ordinary storage
    /// holds the target's other bits ([`AliasTarget::Mixed`]).
    pub(super) fn alias_driver_assignments_of_width<F: Fn(usize) -> usize>(
        &self,
        source: NodeId,
        bindings: &[(IrNetAliasBinding, u32)],
        rhs: &IrExpr,
        target_width: u32,
        terminal_for_group: F,
    ) -> Result<Vec<(IrLhs, IrExpr)>, String> {
        if rhs.is_real() {
            return Err(self.locate_error(
                source,
                format!(
                    "{} has a real RHS for a packed net alias",
                    self.driver_site_label(source)
                ),
            ));
        }
        if bindings.is_empty() || rhs.width() == 0 {
            return Err(self.locate_error(
                source,
                format!("{} has no alias bits", self.driver_site_label(source)),
            ));
        }
        // Convert before gathering ranges so padding and truncation match
        // the ordinary assignment path.
        let rhs = if target_width != rhs.width() {
            IrExpr::convert_to(rhs.clone(), target_width, rhs.signed())
        } else {
            rhs.clone()
        };
        let mut group_bits: HashMap<(usize, u32), u32> = HashMap::new();
        for (binding, rhs_bit) in bindings {
            if let Some(previous) =
                group_bits.insert((binding.group(), binding.group_bit()), *rhs_bit)
            {
                if previous != *rhs_bit {
                    return Err(self.locate_error(
                        source,
                        format!(
                            "{} drives one aliased net bit from multiple RHS bits",
                            self.driver_site_label(source)
                        ),
                    ));
                }
            }
        }
        let mut groups: HashMap<usize, Vec<(IrNetAliasBinding, u32)>> = HashMap::new();
        for (binding, rhs_bit) in bindings {
            groups
                .entry(binding.group())
                .or_default()
                .push((binding.clone(), *rhs_bit));
        }
        let mut group_ids = groups.keys().copied().collect::<Vec<_>>();
        group_ids.sort_unstable();
        let mut result = Vec::with_capacity(group_ids.len());
        for group in group_ids {
            let members = groups.remove(&group).expect("alias group collected above");
            let driver = self
                .structural_driver_signal_for_terminal(source, group, terminal_for_group(group))
                .ok_or_else(|| {
                    self.locate_error(
                        source,
                        format!(
                            "{} has no structural driver mapping for alias group {}",
                            self.driver_site_label(source),
                            group
                        ),
                    )
                })?;
            let width = self.model.net_group(group).width;
            let mapped = members
                .iter()
                .map(|(binding, position)| (binding.group_bit(), rhs.width() - 1 - *position))
                .collect::<HashMap<_, _>>();
            if let Some((low, high, source_low)) = narrow_contribution(&mapped, width) {
                let span = high - low + 1;
                result.push((
                    IrLhs::Part(driver, i64::from(high), i64::from(low), false),
                    IrExpr::new(
                        IrExprKind::PartSel {
                            base: Box::new(rhs.clone()),
                            left: i64::from(source_low + span - 1),
                            right: i64::from(source_low),
                        },
                        span,
                        false,
                        None,
                    ),
                ));
                continue;
            }
            let mut parts = Vec::new();
            let mut remaining = width;
            while remaining != 0 {
                let high = remaining - 1;
                let source_high = mapped.get(&high).copied();
                let mut low = high;
                while low != 0 {
                    let next = mapped.get(&(low - 1)).copied();
                    let compatible = match (source_high, next) {
                        (None, None) => true,
                        (Some(start), Some(next)) => {
                            start.checked_sub(high - low + 1) == Some(next)
                        }
                        _ => false,
                    };
                    if !compatible {
                        break;
                    }
                    low -= 1;
                }
                let span = high - low + 1;
                parts.push(match source_high {
                    None => const_z_expr(span),
                    Some(source_high) => IrExpr::new(
                        IrExprKind::PartSel {
                            base: Box::new(rhs.clone()),
                            left: i64::from(source_high),
                            right: i64::from(source_high - (span - 1)),
                        },
                        span,
                        false,
                        None,
                    ),
                });
                remaining = low;
            }
            let value = if parts.len() == 1 {
                parts.pop().expect("one alias group bit")
            } else {
                IrExpr::new(IrExprKind::Concat { parts }, width, false, None)
            };
            result.push((IrLhs::Whole(driver), value));
        }
        Ok(result)
    }

    pub(in super::super) fn array_net_endpoint(&self, node: NodeId) -> Option<(usize, u64)> {
        let (base, indices) = match self.kind(node) {
            NodeKind::Expr(ExprKind::HierPath { refs, .. }) => {
                return refs
                    .iter()
                    .flatten()
                    .find_map(|root| self.array_net_endpoint(*root));
            }
            NodeKind::Expr(ExprKind::ArraySelect { base, .. })
                if self.array_of(*base).is_none() =>
            {
                let root = self
                    .db
                    .array_select_path(node)
                    .map_or(*base, |(root, _)| root);
                return self.array_net_endpoint(root);
            }
            NodeKind::Expr(ExprKind::ArraySelect { base, indices }) => (*base, indices.clone()),
            NodeKind::Expr(ExprKind::BitSelect { base, index })
                if self.array_of(*base).is_some() =>
            {
                (*base, vec![*index])
            }
            NodeKind::Expr(
                ExprKind::BitSelect { base, .. }
                | ExprKind::PartSelect { base, .. }
                | ExprKind::IndexedPartSelect { base, .. },
            ) => return self.array_net_endpoint(*base),
            _ => return None,
        };
        let array = self.array_of(base)?;
        if !array.is_net || indices.len() < array.dims.len() {
            return None;
        }
        let indices = indices[..array.dims.len()]
            .iter()
            .map(|index| self.eval_bound_i128(*index).ok().map(lhs_integer_expr))
            .collect::<Option<Vec<_>>>()?;
        Some((
            array.ir,
            Self::array_constant_linear_index(array, &indices)?,
        ))
    }

    pub(in super::super) fn build_net_groups(&mut self) -> Result<(), String> {
        let nodes = self.design_nodes();
        // Union-find over the parent/child nets of every inout port. True
        // aliases use a separate bit-level union-find below because one net
        // can contribute disjoint selected bits to different networks.
        let mut parent: HashMap<NodeId, NodeId> = HashMap::new();
        let mut rank: HashMap<NodeId, u8> = HashMap::new();
        let mut inout_ports: Vec<NodeId> = Vec::new();
        let mut array_ports = HashSet::new();
        let mut array_formals = HashSet::new();
        let mut array_endpoints: HashMap<(usize, u64), Vec<Option<AliasBit>>> = HashMap::new();
        // Undriven net-array cells never enter the bit-level graph below.
        let cell_plan = self.plan_net_cells(&nodes)?;
        for node in self.array_globals.sorted_keys() {
            let info = &self.array_globals[&node];
            // Every fixed net-array cell needs a canonical alias view.  The
            // view is also the per-element driver boundary for ordinary
            // `wire`/`tri` arrays; inout-connected cells may replace one or
            // more bits with the already-collapsed peer groups below.
            if self
                .db
                .array_meta(node)
                .and_then(|meta| meta.net_type())
                .and_then(Self::ir_net_kind)
                .is_some()
            {
                for element in 0..self.model.arrays[info.ir].total {
                    if !cell_plan.connected(info.ir, element) {
                        continue;
                    }
                    array_endpoints
                        .entry((info.ir, element))
                        .or_insert_with(|| vec![None; info.elem_width as usize]);
                }
            }
        }
        let mut alias_parent: HashMap<AliasBit, AliasBit> = HashMap::new();
        let mut alias_rank: HashMap<AliasBit, u8> = HashMap::new();
        let mut alias_bits: HashSet<AliasBit> = HashSet::new();
        let mut alias_nets: HashSet<NodeId> = HashSet::new();
        for id in nodes.iter() {
            let NodeKind::NetAlias { nets } = self.kind(*id) else {
                continue;
            };
            if nets.len() < 2 {
                return Err(self.locate_error(
                    *id,
                    format!(
                        "net alias `{}` must contain at least two net expressions",
                        self.display_name(*id)
                    ),
                ));
            }
            let expressions = nets
                .iter()
                .map(|expression| self.alias_expression_bits(*id, *expression))
                .collect::<Result<Vec<_>, _>>()?;
            let Some(first) = expressions.first() else {
                return Err(self.alias_error(*id, "has no net expressions"));
            };
            if first.is_empty() {
                return Err(self.alias_error(*id, "has an empty net expression"));
            }
            for expression in &expressions {
                if expression.len() != first.len() {
                    return Err(
                        self.alias_error(*id, "contains net expressions with different widths")
                    );
                }
                alias_bits.extend(expression.iter().copied());
                alias_nets.extend(expression.iter().filter_map(|bit| bit.net()));
            }
            for expression in expressions.iter().skip(1) {
                for (first, second) in first.iter().zip(expression) {
                    alias_union(&mut alias_parent, &mut alias_rank, *first, *second);
                }
            }
        }
        let true_aliases = alias_nets.clone();
        // Every bit of an alias-participating net gets an explicit mapping:
        // aliased bits use their shared root, while the remaining bits use a
        // singleton network so ordinary net drivers still resolve electrically.
        for net in sorted_node_set(&alias_nets) {
            let width = match self.kind(net) {
                NodeKind::Net { ty, .. } => self
                    .signal_of(net)
                    .map_or(ty.width.unwrap_or(1), |signal| signal.width),
                _ => {
                    return Err(self
                        .alias_error(*nodes.first().unwrap_or(&net), "does not reference a net"))
                }
            };
            for bit in 0..width {
                let bit = AliasBit::Net { net, bit };
                alias_bits.insert(bit);
                alias_find(&mut alias_parent, bit);
            }
        }
        for id in nodes.iter() {
            if let NodeKind::Port {
                direction: DbDirection::Inout,
                high: h,
                low: Some(l),
                ..
            } = self.kind(*id)
            {
                if let NodeKind::Port {
                    high_expr: Some(actual),
                    ..
                } = self.kind(*id)
                {
                    if let Some(pairs) = self.net_array_inout_pairs(*id, *actual, *l)? {
                        // Whole net-array inout ports (SV 23.3.3.5) join each
                        // formal cell with its left-to-left actual cell; the
                        // range partitioner then groups identical runs.
                        for (formal, actual) in pairs {
                            // Undriven peers are closed under these pairs.
                            if !self
                                .array_globals
                                .get(&formal.0)
                                .is_none_or(|info| cell_plan.connected(info.ir, formal.1))
                            {
                                continue;
                            }
                            for bit in 0..formal.2 {
                                let formal = AliasBit::Array {
                                    owner: formal.0,
                                    element: formal.1,
                                    bit,
                                };
                                let actual = AliasBit::Array {
                                    owner: actual.0,
                                    element: actual.1,
                                    bit,
                                };
                                alias_union(&mut alias_parent, &mut alias_rank, actual, formal);
                                alias_bits.extend([actual, formal]);
                            }
                        }
                        inout_ports.push(*id);
                        array_ports.insert(*id);
                        array_formals.insert(*l);
                        continue;
                    }
                    if let Some((endpoint, actual_bits)) = self.array_net_selection(*actual)? {
                        let width = self.model.arrays[endpoint.0].elem_width;
                        let owner = self
                            .array_globals
                            .sorted_keys()
                            .into_iter()
                            .find(|owner| self.array_globals[owner].ir == endpoint.0)
                            .ok_or("array inout endpoint has no owned array")?;
                        let formal_bits = self.alias_expression_bits(*id, *l)?;
                        if actual_bits.len() != formal_bits.len() {
                            return Err(
                                "array inout selection width disagrees with its formal".into()
                            );
                        }
                        let peers = array_endpoints
                            .entry(endpoint)
                            .or_insert_with(|| vec![None; width as usize]);
                        for (physical, formal) in actual_bits.into_iter().zip(formal_bits) {
                            let actual = AliasBit::Array {
                                owner,
                                element: endpoint.1,
                                bit: physical,
                            };
                            if let Some(previous) = peers[physical as usize] {
                                alias_union(&mut alias_parent, &mut alias_rank, previous, actual);
                            } else {
                                peers[physical as usize] = Some(formal);
                            }
                            alias_union(&mut alias_parent, &mut alias_rank, actual, formal);
                            alias_bits.extend([actual, formal]);
                            if let Some(net) = formal.net() {
                                alias_nets.insert(net);
                            }
                        }
                        inout_ports.push(*id);
                        array_ports.insert(*id);
                        continue;
                    }
                    let whole_actual = h.is_some_and(|high| {
                        *actual == high
                            || matches!(
                                self.kind(*actual),
                                NodeKind::Expr(ExprKind::Ref {
                                    target: Some(target)
                                }) if *target == high
                            )
                            || self
                                .hier_path_signal(*actual)
                                .zip(self.signal_of(high))
                                .is_some_and(|(actual, target)| actual.ir == target.ir)
                    });
                    if !whole_actual {
                        let actual_bits = self.alias_expression_bits(*id, *actual)?;
                        let formal_bits = self.alias_expression_bits(*id, *l)?;
                        if actual_bits.len() != formal_bits.len() {
                            return Err(self.locate_error(
                                *id,
                                format!(
                                    "inout port `{}` connects a {}-bit actual to its {}-bit formal",
                                    self.node(*id).name,
                                    actual_bits.len(),
                                    formal_bits.len()
                                ),
                            ));
                        }
                        for (actual, formal) in actual_bits.into_iter().zip(formal_bits) {
                            alias_bits.extend([actual, formal]);
                            alias_nets.extend(actual.net().into_iter().chain(formal.net()));
                            alias_union(&mut alias_parent, &mut alias_rank, actual, formal);
                        }
                        inout_ports.push(*id);
                        array_ports.insert(*id);
                        continue;
                    }
                }
                // An expression-only actual has already joined the bit graph
                // above. A missing high declaration and actual denotes a top/open port.
                let Some(h) = h else {
                    continue;
                };
                // A true alias that touches one side of an inout connection
                // must absorb the other side into the same bit-level union.
                // Otherwise the later whole-net inout collapse would create a
                // second resolved object and split the alias electrically.
                if alias_nets.contains(h) || alias_nets.contains(l) {
                    let high_width = match self.kind(*h) {
                        NodeKind::Net { ty, .. } => self
                            .signal_of(*h)
                            .map_or(ty.width.unwrap_or(1), |signal| signal.width),
                        _ => 1,
                    };
                    let low_width = match self.kind(*l) {
                        NodeKind::Net { ty, .. } => self
                            .signal_of(*l)
                            .map_or(ty.width.unwrap_or(1), |signal| signal.width),
                        _ => 1,
                    };
                    if high_width != low_width {
                        return Err(self.locate_error(
                            *id,
                            format!(
                                "inout port `{}` connects alias nets with different widths",
                                self.node(*id).name
                            ),
                        ));
                    }
                    alias_nets.insert(*h);
                    alias_nets.insert(*l);
                    for bit in 0..high_width {
                        let high = AliasBit::Net { net: *h, bit };
                        let low = AliasBit::Net { net: *l, bit };
                        alias_bits.insert(high);
                        alias_bits.insert(low);
                        alias_find(&mut alias_parent, high);
                        alias_find(&mut alias_parent, low);
                        alias_union(&mut alias_parent, &mut alias_rank, high, low);
                    }
                }
                inout_ports.push(*id);
                union(&mut parent, &mut rank, *h, *l);
            } else if let NodeKind::Port {
                direction: DbDirection::Inout,
                high,
                high_expr,
                low: None,
                ..
            } = self.kind(*id)
            {
                // A select or concatenation port expression (SV 23.2.2.1)
                // joins its bits with the actual's bits, MSB to MSB, like a
                // selected actual above.
                if let (Some(internal), Some(actual)) =
                    (self.db.port_internal_expression(*id), high_expr.or(*high))
                {
                    let actual_bits = self.alias_expression_bits(*id, actual)?;
                    let formal_bits = self.alias_expression_bits(*id, internal)?;
                    if actual_bits.len() != formal_bits.len() {
                        return Err(self.locate_error(
                            *id,
                            format!(
                                "inout port `{}` connects a {}-bit actual to its {}-bit port expression",
                                self.node(*id).name,
                                actual_bits.len(),
                                formal_bits.len()
                            ),
                        ));
                    }
                    for (actual, formal) in actual_bits.into_iter().zip(formal_bits) {
                        alias_bits.extend([actual, formal]);
                        alias_nets.extend(actual.net().into_iter().chain(formal.net()));
                        alias_union(&mut alias_parent, &mut alias_rank, actual, formal);
                    }
                    inout_ports.push(*id);
                    array_ports.insert(*id);
                    continue;
                }
                if high.is_some() || high_expr.is_some() {
                    return Err(self.locate_error(
                        *id,
                        format!(
                            "inout port `{}` has no child-side connection",
                            self.node(*id).name
                        ),
                    ));
                }
            }
        }

        // Input and output ports whose sink would differ from its source,
        // and ports with selected actuals, merge like inout connections and
        // lose their link (`nets/port_merges.rs`, decisions A21-D4, A21-D5).
        let writers = self.net_writer_index(&nodes);
        // Converting ports join their bits for a strength reader an earlier
        // lowering found (T1-D13); the others are indexed for this
        // lowering's readers. The joined nets are bit-level nets for the
        // merge decision below.
        let converting = self.converting_links(&port_merges::MergeContext {
            nodes: &nodes,
            writers: &writers,
            parent: &parent,
            true_aliases: &true_aliases,
            bit_nets: &alias_nets,
            cells: &cell_plan,
        });
        let mut joined_ports = Vec::new();
        for link in converting {
            if !self.strength_links.requested.contains(&link.port) {
                self.strength_links
                    .links
                    .insert(link.port, (link.sink, link.source));
                self.strength_links
                    .by_sink
                    .entry(link.sink)
                    .or_default()
                    .push(link.port);
                continue;
            }
            for (formal, actual) in &link.pairs {
                alias_bits.extend([*actual, *formal]);
                alias_nets.extend(actual.net().into_iter().chain(formal.net()));
                alias_union(&mut alias_parent, &mut alias_rank, *actual, *formal);
            }
            if link.sink_wider {
                self.strength_links.masked.insert(link.port, link.joined);
            } else {
                joined_ports.push(link.port);
            }
            self.strength_links.pairs.insert(link.port, link.pairs);
        }
        let merges = self.merged_net_ports(&port_merges::MergeContext {
            nodes: &nodes,
            writers: &writers,
            parent: &parent,
            true_aliases: &true_aliases,
            bit_nets: &alias_nets,
            cells: &cell_plan,
        });
        let mut merged_ports = HashSet::new();
        for port in &merges.whole {
            let Some((_, actual, formal)) = self.whole_port_connection(*port) else {
                return Err("merged port lost its whole connection".into());
            };
            inout_ports.push(*port);
            union(&mut parent, &mut rank, actual, formal);
            self.port_aliases.insert(*port);
            merged_ports.insert(*port);
        }
        for merge in &merges.selected {
            for (actual, formal) in &merge.bits {
                alias_bits.extend([*actual, *formal]);
                alias_nets.extend(actual.net().into_iter().chain(formal.net()));
                alias_union(&mut alias_parent, &mut alias_rank, *actual, *formal);
            }
            inout_ports.push(merge.port);
            array_ports.insert(merge.port);
            self.port_aliases.insert(merge.port);
            merged_ports.insert(merge.port);
        }
        // A joined converting port is a selected merge; one that keeps a link
        // for its sink's other bits still joins the net types of its pairs.
        for port in joined_ports {
            inout_ports.push(port);
            array_ports.insert(port);
            self.port_aliases.insert(port);
        }
        merged_ports.extend(self.strength_links.pairs.keys().copied());
        self.warn_unmerged_uwire_ports(&nodes, &merged_ports);

        // Port traversal order must not split a whole-net connection from a
        // selected or explicitly aliased endpoint discovered later.
        let mut whole_components: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        for member in sorted_node_ids(&parent) {
            let root = find(&mut parent, member);
            whole_components.entry(root).or_default().push(member);
        }
        let mut whole_components = whole_components.into_values().collect::<Vec<_>>();
        for component in &mut whole_components {
            component.sort_by_key(|member| member.index());
        }
        whole_components.sort_by_key(|component| component[0].index());
        for component in &whole_components {
            if !component.iter().any(|member| alias_nets.contains(member)) {
                continue;
            }
            let first = component[0];
            let width = self
                .signal_of(first)
                .ok_or("inout component has no packed storage")?
                .width;
            for member in component {
                if self
                    .signal_of(*member)
                    .is_none_or(|signal| signal.width != width)
                {
                    return Err("inout component contains incompatible storage widths".into());
                }
                alias_nets.insert(*member);
                for bit in 0..width {
                    let first = AliasBit::Net { net: first, bit };
                    let other = AliasBit::Net { net: *member, bit };
                    alias_bits.extend([first, other]);
                    alias_union(&mut alias_parent, &mut alias_rank, first, other);
                }
            }
        }
        for member in sorted_node_set(&alias_nets) {
            let width = self
                .signal_of(member)
                .ok_or("alias member has no packed storage")?
                .width;
            for bit in 0..width {
                let bit = AliasBit::Net { net: member, bit };
                alias_bits.insert(bit);
                alias_find(&mut alias_parent, bit);
            }
        }

        // Include unconnected array bits in the same partitioner as aliases.
        // Their singleton roots can form wide electrical runs too.
        for ((array, element), peers) in &array_endpoints {
            let owner = self
                .array_globals
                .unordered()
                .filter_map(|(owner, info)| (info.ir == *array).then_some(*owner))
                .min_by_key(|owner| owner.index())
                .ok_or("net-array owner is missing")?;
            for (bit, peer) in peers.iter().enumerate() {
                if peer.is_none() {
                    let point = AliasBit::Array {
                        owner,
                        element: *element,
                        bit: bit as u32,
                    };
                    alias_bits.insert(point);
                    alias_find(&mut alias_parent, point);
                }
            }
        }
        let type_plan = self.build_port_net_type_plan(
            &nodes,
            &alias_nets,
            &alias_bits,
            &cell_plan,
            &merged_ports,
        )?;
        self.publish_undriven_net_cells(&cell_plan, &type_plan)?;
        let mut uwire_drivers: HashMap<usize, std::collections::BTreeMap<usize, NodeId>> =
            HashMap::new();

        let mut alias_buckets: HashMap<AliasBit, Vec<AliasBit>> = HashMap::new();
        let mut alias_bits = alias_bits.into_iter().collect::<Vec<_>>();
        alias_bits.sort_by_key(|bit| bit.sort_key());
        for bit in alias_bits {
            let root = alias_find(&mut alias_parent, bit);
            alias_buckets.entry(root).or_default().push(bit);
        }
        let mut alias_groups = alias_buckets.into_values().collect::<Vec<_>>();
        for bits in &mut alias_groups {
            bits.sort_by_key(|bit| bit.sort_key());
        }
        let mut owner_widths = HashMap::new();
        alias_groups.sort_by_cached_key(|bits| self.electrical_column_key(bits, &mut owner_widths));
        let mut array_alias_bindings: HashMap<(usize, u64), Vec<IrNetAliasBinding>> =
            HashMap::new();
        let alias_runs = self.partition_electrical_bits(alias_groups, &nodes, &type_plan)?;
        let first_alias_group = self.model.net_groups.len();
        for run in alias_runs {
            let width = run.len() as u32;
            let bits = run.iter().flatten().copied().collect::<Vec<_>>();
            let member_key = |bit: AliasBit| match bit {
                AliasBit::Net { net, .. } => (net, None),
                AliasBit::Array { owner, element, .. } => (owner, Some(element)),
            };
            let mut members = bits.iter().copied().map(member_key).collect::<Vec<_>>();
            members.sort_by_key(|(owner, element)| (owner.0, *element));
            members.dedup();
            let names = members
                .iter()
                .map(|(member, element)| match element {
                    Some(element) => format!("{}[{element}]", self.display_name(*member)),
                    None => self.display_name(*member),
                })
                .collect::<Vec<_>>()
                .join(", ");
            let shown = format!("net alias group {{{names}}}");
            let first_bit = bits
                .first()
                .copied()
                .ok_or_else(|| "net alias group has no member nets".to_string())?;
            let first_owner = first_bit.owner();
            let first_signed = match first_bit {
                AliasBit::Net { net, .. } => match self.kind(net) {
                    NodeKind::Net { ty, .. } => ty.signed,
                    _ => return Err(self.alias_error(net, "does not reference a net")),
                },
                AliasBit::Array { owner, .. } => self
                    .array_globals
                    .get(&owner)
                    .map(|info| info.signed)
                    .ok_or_else(|| self.alias_error(owner, "has no array storage"))?,
            };
            let point = first_bit.point();
            let resolved_type = type_plan
                .resolved(point)
                .ok_or("selected net group has no type-collapse plan")?;
            if run.iter().any(|column| {
                column.iter().any(|bit| {
                    type_plan.component(bit.point()) != type_plan.component(column[0].point())
                })
            }) {
                return Err("selected net storage and type-collapse components disagree".into());
            }
            let kind = Self::ir_net_kind(resolved_type.kind)
                .ok_or("selected net group has an unsupported effective net type")?;
            if members.len() > LLG_MAX_NET_DRIVERS {
                return Err(self.locate_error(
                    first_owner,
                    format!(
                        "{shown}: {} members exceed the runtime driver-count range",
                        members.len()
                    ),
                ));
            }
            let name = match first_bit {
                AliasBit::Array {
                    owner,
                    element,
                    bit,
                } if members.len() == 1 => {
                    let array = self.array_globals[&owner].ir;
                    format!("g_array_net_{array}_{element}_{bit}")
                }
                _ => format!("g_net_{}", self.model.net_groups.len()),
            };
            let gidx = self.model.net_groups.len();
            let propagation_delay = self.net_propagation_delay_for_members(
                &resolved_type.delay_members,
                resolved_type.aliased_delay_members,
                &shown,
                Some(gidx),
            )?;
            self.model.net_groups.push(crate::sim::ir::IrNetGroup {
                c_name: name.clone(),
                width,
                signed: first_signed,
                kind,
                n_drivers: members.len(),
                driver_strengths: vec![(6, 6); members.len()],
                propagation_delay,
                propagation_segments: Vec::new(),
                starts_unknown: false,
                driven_runs: Vec::new(),
                runtime_delay: false,
                strength_view: None,
                silent_slots: members.len(),
                plain: false,
            });
            for (group_bit, bit) in run
                .iter()
                .enumerate()
                .flat_map(|(index, bits)| bits.iter().map(move |bit| (index as u32, bit)))
            {
                let key = member_key(*bit);
                let slot = members
                    .iter()
                    .position(|member| *member == key)
                    .expect("alias group member list contains every alias bit owner");
                let binding = IrNetAliasBinding {
                    group: gidx,
                    slot,
                    signal_bit: bit.bit(),
                    group_bit,
                };
                match *bit {
                    AliasBit::Net { net, .. } => {
                        let info = self.sig_globals.get(&net).ok_or_else(|| {
                            format!(
                                "{shown}: member `{}` has no collected signal storage",
                                self.display_name(net)
                            )
                        })?;
                        self.model.signals[info.ir].net_alias.push(binding);
                        self.invalidate_signal_names();
                    }
                    AliasBit::Array { owner, element, .. } => {
                        let array = self
                            .array_globals
                            .get(&owner)
                            .ok_or_else(|| self.alias_error(owner, "has no array storage"))?
                            .ir;
                        array_alias_bindings
                            .entry((array, element))
                            .or_default()
                            .push(binding);
                    }
                }
            }
            let normal_members = members
                .iter()
                .filter_map(|(member, element)| element.is_none().then_some(*member))
                .collect::<Vec<_>>();
            let sources = self.structural_site_sources(&nodes, &writers, &normal_members)?;
            let fallback = run.iter().flatten().copied().collect::<Vec<_>>();
            self.note_uwire_drivers(&type_plan, &fallback, &sources, &mut uwire_drivers);
            for (source, strengths) in sources {
                let signal = self.add_structural_driver(gidx, source, strengths)?;
                self.record_wired_driver_site(source, signal);
            }
        }
        self.keep_deferral_for_spanning_views(first_alias_group, &array_alias_bindings);

        // Bucket every distinct member by its union root (a parent net shared
        // by several ports lands in one group).
        let mut members: HashSet<NodeId> = HashSet::new();
        for port in &inout_ports {
            if let NodeKind::Port {
                high: Some(h),
                low: Some(l),
                ..
            } = self.kind(*port)
            {
                if !array_ports.contains(port) && !alias_nets.contains(h) {
                    members.insert(*h);
                }
                if !alias_nets.contains(l) && !array_formals.contains(l) {
                    members.insert(*l);
                }
            }
        }
        let mut buckets: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        for m in sorted_node_set(&members) {
            let r = find(&mut parent, m);
            buckets.entry(r).or_default().push(m);
        }
        let mut groups: Vec<Vec<NodeId>> = buckets.into_values().collect();
        for g in &mut groups {
            g.sort_by_key(|id| id.0);
        }
        groups.sort_by_key(|g| g[0].0);

        let mut member_slots: HashMap<NodeId, (String, usize)> = HashMap::new();
        let mut old_globals: HashMap<String, NodeId> = HashMap::new();
        let global_index = self.signal_global_index();
        for members in &groups {
            let names = members
                .iter()
                .map(|m| self.display_name(*m))
                .collect::<Vec<_>>()
                .join(", ");
            let joined = format!("inout-net group {{{names}}}");
            // 1. Members must be plain nets (vars/arrays cannot resolve).
            if let Some(bad) = members
                .iter()
                .find(|m| !matches!(self.kind(**m), NodeKind::Net { .. }))
            {
                return Err(self.locate_error(
                    *bad,
                    format!(
                        "{joined}: member `{}` is not a net",
                        self.display_name(*bad)
                    ),
                ));
            }
            // 2. Widths must agree across the collapsed net.
            let first_ty = match self.kind(members[0]) {
                NodeKind::Net { ty, .. } => ty.clone(),
                _ => unreachable!("validated above"),
            };
            let width = self
                .signal_of(members[0])
                .map_or(first_ty.width.unwrap_or(1), |signal| signal.width);
            if let Some(bad) = members.iter().skip(1).find(|m| match self.kind(**m) {
                NodeKind::Net { ty, .. } => {
                    self.signal_of(**m)
                        .map_or(ty.width.unwrap_or(1), |signal| signal.width)
                        != width
                }
                _ => true,
            }) {
                return Err(self.locate_error(
                    *bad,
                    format!(
                        "{joined}: member `{}` has a different width than `{}`",
                        self.display_name(*bad),
                        self.display_name(members[0])
                    ),
                ));
            }
            // 3. Port orientation, not member order, selects the resolver.
            // Alias compatibility was checked before introducing any port edge.
            let point = NetPoint::Whole(members[0]);
            let resolved_type = type_plan
                .resolved(point)
                .ok_or("inout group has no type-collapse plan")?;
            if members.iter().any(|member| {
                type_plan.component(NetPoint::Whole(*member)) != type_plan.component(point)
            }) {
                return Err("inout storage and type-collapse components disagree".into());
            }
            let kind = Self::ir_net_kind(resolved_type.kind)
                .ok_or("inout group has an unsupported effective net type")?;
            // 4. Driver counts must fit the emitted runtime integer field.
            if members.len() > LLG_MAX_NET_DRIVERS {
                return Err(self.locate_error(
                    members[0],
                    format!(
                        "{joined}: {}-member group exceeds the runtime driver-count range",
                        members.len()
                    ),
                ));
            }
            // 5. Constant packed selects are admitted as masked contributions
            //    to the member's dedicated slot. Dynamic selects, NBA writes
            //    and task `sv4_t*` actuals would bypass the resolution cell.
            if let Some(reason) = self.unsupported_member_write(&nodes, &writers, members) {
                return Err(self.locate_error(members[0], format!("{joined}: {reason}")));
            }
            let propagation_delay = self.net_propagation_delay_for_members(
                &resolved_type.delay_members,
                resolved_type.aliased_delay_members,
                &joined,
                Some(self.model.net_groups.len()),
            )?;

            // Group is valid: assign one driver slot per member (NodeId
            // order) and redirect every member's storage to the resolved cell.
            let name = format!("g_net_{}", self.model.net_groups.len());
            let gidx = self.model.net_groups.len();
            let mut renamed = Vec::new();
            for (slot, m) in members.iter().enumerate() {
                let old_global = self.sig_globals.get(m).map(|i| i.global.clone());
                if let Some(info) = self.sig_globals.get_mut(m) {
                    info.global = format!("{name}.resolved");
                    info.net_driver = Some((name.clone(), slot));
                    if let Some(sig) = self.model.signals.get_mut(info.ir) {
                        sig.c_name = format!("{name}.resolved");
                        sig.net_driver = Some((gidx, slot));
                        self.invalidate_signal_names();
                    }
                }
                if let Some(g) = old_global {
                    old_globals.insert(g.clone(), *m);
                    renamed.push(g);
                }
                member_slots.insert(*m, (name.clone(), slot));
            }
            // Keep the deterministic emission Vec (`signals`) in sync with
            // the global map so `emit_signals` skips members, and point the
            // name fallbacks (refs resolved by name) at the resolved cell.
            // Records of earlier groups' globals were renamed with them.
            for old_global in &renamed {
                let Some((n, slot)) = old_globals
                    .get(old_global)
                    .and_then(|m| member_slots.get(m))
                    .cloned()
                else {
                    continue;
                };
                self.retarget_signal_global(
                    &global_index,
                    old_global,
                    &format!("{n}.resolved"),
                    (&n, slot),
                    true,
                );
            }
            self.model.net_groups.push(crate::sim::ir::IrNetGroup {
                c_name: name.clone(),
                width,
                signed: first_ty.signed,
                kind,
                n_drivers: members.len(),
                driver_strengths: vec![(6, 6); members.len()],
                propagation_delay,
                propagation_segments: Vec::new(),
                starts_unknown: false,
                driven_runs: Vec::new(),
                runtime_delay: false,
                strength_view: None,
                silent_slots: 0,
                plain: false,
            });
            for member in members {
                let Some(signal) = self.sig_globals.get(member).map(|info| info.ir) else {
                    continue;
                };
                let id = self.record_structural_driver(signal)?;
                self.insert_structural_driver_site(
                    (self.structural_site_owner(*member), *member, gidx),
                    id,
                );
            }
            let sources = self.structural_site_sources(&nodes, &writers, members)?;
            if let Some(component) = type_plan
                .contains_uwire(point)
                .then(|| type_plan.component(point))
                .flatten()
            {
                for (source, _) in &sources {
                    uwire_drivers
                        .entry(component)
                        .or_default()
                        .insert(source.index(), *source);
                }
            }
            for (source, strengths) in sources {
                let signal = self.add_structural_driver(gidx, source, strengths)?;
                self.record_wired_driver_site(source, signal);
            }
        }

        // Declaration initializers on grouped members (`wire bus = 8'hzz;`)
        // are applied through their driver slot instead of a direct write to
        // the resolved cell.
        let mut keep = Vec::new();
        for (info, c) in std::mem::take(&mut self.scalar_inits) {
            match old_globals
                .get(&info.global)
                .and_then(|m| member_slots.get(m))
            {
                Some((net, slot)) => self.net_inits.push((net.clone(), *slot, c)),
                None => keep.push((info, c)),
            }
        }
        self.scalar_inits = keep;
        self.build_wired_net_groups(&nodes, &writers)?;
        self.publish_array_net_cells(
            array_endpoints,
            &nodes,
            &type_plan,
            array_alias_bindings,
            &mut uwire_drivers,
        )?;
        self.check_uwire_drivers(&uwire_drivers)
    }

    /// Record which uwire bit networks each structural source drives, so
    /// disjoint selected drivers stay legal. A target whose bits cannot be
    /// mapped counts against every uwire network among `fallback`.
    pub(super) fn note_uwire_drivers(
        &self,
        type_plan: &super::net_collapse::NetCollapsePlan,
        fallback: &[AliasBit],
        sources: &[(NodeId, (u8, u8))],
        drivers: &mut HashMap<usize, std::collections::BTreeMap<usize, NodeId>>,
    ) {
        if !type_plan.any_uwire() {
            return;
        }
        let uwire = fallback
            .iter()
            .filter(|bit| type_plan.contains_uwire(bit.point()))
            .filter_map(|bit| type_plan.component(bit.point()))
            .collect::<HashSet<_>>();
        if uwire.is_empty() {
            return;
        }
        for (source, _) in sources {
            for target in self.structural_source_targets(*source) {
                match self.alias_expression_bits(*source, target) {
                    Ok(bits) => {
                        for component in bits
                            .iter()
                            .filter(|bit| type_plan.contains_uwire(bit.point()))
                            .filter_map(|bit| type_plan.component(bit.point()))
                        {
                            drivers
                                .entry(component)
                                .or_default()
                                .insert(source.index(), *source);
                        }
                    }
                    Err(_) => {
                        for component in &uwire {
                            drivers
                                .entry(*component)
                                .or_default()
                                .insert(source.index(), *source);
                        }
                    }
                }
            }
        }
    }

    /// IEEE 1800-2009 6.6.2: a uwire collapsed through ports with other nets
    /// still allows one driver for each bit of the simulated net.
    fn check_uwire_drivers(
        &self,
        drivers: &HashMap<usize, std::collections::BTreeMap<usize, NodeId>>,
    ) -> Result<(), String> {
        let mut violations = drivers
            .values()
            .filter(|sources| sources.len() > 1)
            .collect::<Vec<_>>();
        violations.sort_by_key(|sources| sources.keys().copied().collect::<Vec<_>>());
        let Some(sources) = violations.first() else {
            return Ok(());
        };
        let names = sources
            .values()
            .map(|source| {
                format!(
                    "{}:{}:{}",
                    self.node(*source).file.as_deref().unwrap_or("<unknown>"),
                    self.node(*source).line,
                    self.node(*source).col,
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        // Located at the first driver; the text lists every driver.
        let message = format!(
            "a collapsed uwire net has {} drivers; uwire allows one (IEEE 1800-2009 6.6.2): {names}",
            sources.len()
        );
        Err(match sources.values().next() {
            Some(first) => self.locate_error(*first, message),
            None => message,
        })
    }

    /// LHS/terminal expressions through which a structural source drives.
    pub(super) fn structural_source_targets(&self, source: NodeId) -> Vec<NodeId> {
        match self.kind(source) {
            NodeKind::ContAssign { .. } => self
                .node(source)
                .children
                .first()
                .copied()
                .into_iter()
                .collect(),
            NodeKind::Gate { .. } => self.gate_driven_terms(source),
            NodeKind::Port {
                direction,
                high,
                low,
                high_expr,
                ..
            } => match direction {
                DbDirection::Input => self.port_child_target(source, *low).into_iter().collect(),
                DbDirection::Output => high_expr.or(*high).into_iter().collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// The child-side storage an input port link writes: the whole internal
    /// symbol, or the port expression of a select or explicit ANSI port.
    pub(super) fn port_child_target(&self, port: NodeId, low: Option<NodeId>) -> Option<NodeId> {
        low.or_else(|| self.db.port_internal_expression(port))
    }

    pub(super) fn add_structural_driver(
        &mut self,
        group: usize,
        source: NodeId,
        strengths: (u8, u8),
    ) -> Result<usize, String> {
        self.add_structural_driver_for_terminal(group, source, strengths, 0)
    }

    /// Add a canonical contribution slot for one primitive output terminal.
    /// Terminal zero uses the original source/group identity; later outputs
    /// get an independent slot when they share that resolved group.
    pub(super) fn add_structural_driver_for_terminal(
        &mut self,
        group: usize,
        source: NodeId,
        strengths: (u8, u8),
        terminal: usize,
    ) -> Result<usize, String> {
        let owner = self.structural_site_owner(source);
        let existing = if terminal == 0 {
            self.structural_driver_sites.get(&(owner, source, group))
        } else {
            self.structural_driver_terminal_sites
                .get(&(owner, source, group, terminal))
        };
        if let Some(signal) = existing {
            return self
                .structural_drivers
                .get(signal.0 as usize)
                .map(|record| record.signal)
                .ok_or_else(|| format!("structural driver {} has no recorded signal", signal.0));
        }
        let net = self
            .model
            .net_groups
            .get(group)
            .ok_or_else(|| format!("structural driver references missing net group {group}"))?;
        let slot = net.n_drivers;
        if slot >= LLG_MAX_NET_DRIVERS {
            return Err(format!(
                "resolved net `{}` has more structural drivers than the runtime can represent",
                self.model
                    .signals
                    .iter()
                    .position(|signal| {
                        signal.net_driver.is_some_and(|(owner, _)| owner == group)
                            && signal.hdl_name.is_some()
                    })
                    .map_or_else(
                        || "unnamed net storage".to_owned(),
                        |signal| self.signal_label(signal)
                    )
            ));
        }
        let net = &mut self.model.net_groups[group];
        net.n_drivers += 1;
        net.driver_strengths.push(strengths);
        let c_name = net.c_name.clone();
        let width = net.width;
        let signed = net.signed;
        let signal = self.model.signals.len();
        self.model.signals.push(IrSignal {
            fixed_default: None,
            c_name: format!("{c_name}.resolved"),
            hdl_name: None,
            ty: IrType::Packed {
                width,
                signed,
                two_state: false,
            },
            net_driver: Some((group, slot)),
            net_alias: Vec::new(),
            alias: None,
            omit: false,
        });
        let id = self.record_structural_driver(signal)?;
        if terminal == 0 {
            self.insert_structural_driver_site((owner, source, group), id);
        } else {
            self.structural_driver_terminal_sites
                .insert((owner, source, group, terminal), id);
        }
        Ok(signal)
    }

    fn record_structural_driver(&mut self, signal: usize) -> Result<DriverId, String> {
        let id = DriverId(
            u32::try_from(self.structural_drivers.len())
                .map_err(|_| "structural driver id space exhausted".to_string())?,
        );
        self.structural_drivers
            .push(StructuralDriverRecord { signal });
        Ok(id)
    }

    pub(super) fn structural_driver_signal(&self, source: NodeId, group: usize) -> Option<usize> {
        let owner = self.structural_site_owner(source);
        self.structural_driver_sites
            .get(&(owner, source, group))
            .and_then(|id| self.structural_drivers.get(id.0 as usize))
            .map(|record| record.signal)
    }

    pub(super) fn structural_driver_signal_for_terminal(
        &self,
        source: NodeId,
        group: usize,
        terminal: usize,
    ) -> Option<usize> {
        if terminal == 0 {
            return self.structural_driver_signal(source, group);
        }
        let owner = self.structural_site_owner(source);
        self.structural_driver_terminal_sites
            .get(&(owner, source, group, terminal))
            .and_then(|id| self.structural_drivers.get(id.0 as usize))
            .map(|record| record.signal)
    }

    pub(super) fn has_structural_driver(&self, source: NodeId) -> bool {
        let owner = self.structural_site_owner(source);
        self.structural_driver_sources.contains(&(owner, source))
    }

    fn insert_structural_driver_site(&mut self, key: (NodeId, NodeId, usize), id: DriverId) {
        self.structural_driver_sources.insert((key.0, key.1));
        self.structural_driver_sites.insert(key, id);
    }

    /// Return the concrete module instance that owns a structural source.
    /// Driver storage belongs to that instance even when a frontend preserves
    /// one source declaration identity across elaborated instances.
    fn structural_site_owner(&self, source: NodeId) -> NodeId {
        self.owning_inst(source).unwrap_or(source)
    }

    /// Resolve the strength of an output-port link from the port metadata and
    /// its child-side net declaration.  Slang attaches a net declaration's
    /// drive strength to that child net (the port symbol itself has no
    /// independent drive-strength syntax), while a port can still carry
    /// explicit metadata in a future frontend snapshot.  Keep the fallback
    /// strong/strong so variable outputs and ordinary implicit nets retain
    /// the default structural-driver strength.
    pub(super) fn effective_port_driver_strengths(
        &self,
        port: NodeId,
        explicit0: Strength,
        explicit1: Strength,
        low: Option<NodeId>,
    ) -> Result<(u8, u8), String> {
        // An omitted input under `unconnected_drive` is a pull source on the
        // formal (IEEE 1364-2001 19.9): pull strength for its value only.
        if let NodeKind::Port {
            direction: DbDirection::Input,
            high: None,
            high_expr: None,
            ..
        } = self.kind(port)
        {
            let drive = self
                .node(port)
                .parent
                .map_or(UnconnectedDrive::None, |instance| {
                    self.db.unconnected_drive(instance)
                });
            match drive {
                UnconnectedDrive::Pull0 => return Ok((5, 0)),
                UnconnectedDrive::Pull1 => return Ok((0, 5)),
                UnconnectedDrive::None | UnconnectedDrive::Unsupported => {}
            }
        }
        let (strength0, strength1) =
            if explicit0 == Strength::Unspecified && explicit1 == Strength::Unspecified {
                match low.map(|id| self.kind(id)) {
                    Some(NodeKind::Net {
                        strength0,
                        strength1,
                        ..
                    }) => (*strength0, *strength1),
                    _ => (explicit0, explicit1),
                }
            } else {
                (explicit0, explicit1)
            };
        port_driver_strengths(strength0, strength1, &self.display_name(port))
    }

    /// IEEE 1364-2001 6.1.4 lists the net types that accept a continuous
    /// assignment drive strength and IEEE 1800-2009 10.3.4 excludes supply0
    /// and supply1: a supply net already carries supply strength.
    fn reject_supply_drive_strength(
        &self,
        assignment: NodeId,
        net: NodeId,
        strength0: Strength,
        strength1: Strength,
    ) -> Result<(), String> {
        // Supply nets take no assignment strength at any width (10.3.4);
        // other nets take one at any width (T1-D14).
        if strength0 == Strength::Unspecified && strength1 == Strength::Unspecified {
            return Ok(());
        }
        if let NodeKind::Net {
            net_type: NetType::Supply0 | NetType::Supply1,
            ..
        } = self.kind(net)
        {
            return Err(self.locate_error(
                assignment,
                format!(
                    "drive strength on continuous assignment to supply net `{}` is not permitted (IEEE 1364-2001 6.1.4, IEEE 1800-2009 10.3.4)",
                    self.display_name(net)
                ),
            ));
        }
        Ok(())
    }

    #[allow(clippy::type_complexity)]
    fn structural_site_sources(
        &self,
        nodes: &[NodeId],
        writers: &NetWriterIndex,
        members: &[NodeId],
    ) -> Result<Vec<(NodeId, (u8, u8))>, String> {
        let member_set: HashSet<NodeId> = members.iter().copied().collect();
        let mut sources: HashMap<NodeId, (u8, u8)> = HashMap::new();
        for position in writers.candidates(members) {
            let id = nodes[position];
            if let Some(site) = self.clocking_net_site(id, &member_set) {
                sources.insert(id, site);
                continue;
            }
            match self.kind(id) {
                NodeKind::ContAssign {
                    strength0,
                    strength1,
                    ..
                } => {
                    let Some(lhs) = self.node(id).children.first().copied() else {
                        continue;
                    };
                    if let Some(member) = self.nested_member_target(lhs, &member_set) {
                        self.reject_supply_drive_strength(id, member, *strength0, *strength1)?;
                        let strengths = continuous_assignment_strengths(
                            *strength0,
                            *strength1,
                            &self.display_name(id),
                        )
                        .map_err(|error| self.locate_error(id, error))?;
                        sources.insert(id, strengths);
                    }
                }
                NodeKind::Gate {
                    prim_type,
                    strength0,
                    strength1,
                    ..
                } => {
                    if self
                        .gate_driven_terms(id)
                        .into_iter()
                        .any(|term| self.nested_member_target(term, &member_set).is_some())
                    {
                        let strengths = gate_driver_strengths(
                            *prim_type,
                            *strength0,
                            *strength1,
                            &self.display_name(id),
                        )?;
                        sources.entry(id).or_insert(strengths);
                    }
                }
                NodeKind::Port {
                    direction,
                    high,
                    low,
                    high_expr,
                    strength0,
                    strength1,
                    ..
                } => {
                    // A merged port is no driver: its nets are one group.
                    if self.port_aliases.contains(&id) {
                        continue;
                    }
                    let target = match direction {
                        DbDirection::Input => self.port_child_target(id, *low),
                        DbDirection::Output => high_expr.or(*high),
                        _ => None,
                    };
                    if target.is_some_and(|target| {
                        self.nested_member_target(target, &member_set).is_some()
                    }) {
                        let strengths =
                            self.effective_port_driver_strengths(id, *strength0, *strength1, *low)?;
                        sources.entry(id).or_insert(strengths);
                    }
                }
                _ => {}
            }
        }
        let mut sources = sources.into_iter().collect::<Vec<_>>();
        sources.sort_by_key(|(source, _)| source.index());
        Ok(sources)
    }

    pub(super) fn ir_net_kind(net_type: NetType) -> Option<crate::sim::ir::IrNetKind> {
        match net_type {
            NetType::Wire | NetType::Tri | NetType::Uwire | NetType::Logic => {
                Some(crate::sim::ir::IrNetKind::Wire)
            }
            NetType::Wand | NetType::TriAnd => Some(crate::sim::ir::IrNetKind::Wand),
            NetType::Wor | NetType::TriOr => Some(crate::sim::ir::IrNetKind::Wor),
            NetType::Tri0 => Some(crate::sim::ir::IrNetKind::Tri0),
            NetType::Tri1 => Some(crate::sim::ir::IrNetKind::Tri1),
            NetType::Supply0 => Some(crate::sim::ir::IrNetKind::Supply0),
            NetType::Supply1 => Some(crate::sim::ir::IrNetKind::Supply1),
            NetType::TriReg | NetType::Reg | NetType::None | NetType::Unsupported => None,
        }
    }

    /// Build one resolved group per standalone scalar wire, tri, or wired net.
    /// Unlike collapsed inout groups, driver identity belongs to the
    /// continuous-assignment site, not to the declaration: two `assign w =
    /// ...` statements must retain two contributions even though both target
    /// the same net object. Ordinary nets participating in module ports or
    /// interfaces stay on the existing link/inout path.
    fn build_wired_net_groups(
        &mut self,
        nodes: &[NodeId],
        writers: &NetWriterIndex,
    ) -> Result<(), String> {
        let grouped_members: HashSet<NodeId> = nodes
            .iter()
            .filter_map(|id| {
                self.sig_globals.get(id).and_then(|info| {
                    self.model.signals.get(info.ir).and_then(|signal| {
                        (signal.net_driver.is_some() || !signal.net_alias.is_empty()).then_some(*id)
                    })
                })
            })
            .collect();
        let standalone: Vec<(NodeId, crate::sim::ir::IrNetKind)> = nodes
            .iter()
            .filter_map(|id| match self.kind(*id) {
                NodeKind::Net { net_type, .. } => match net_type {
                    NetType::Wire | NetType::Tri | NetType::Uwire | NetType::Logic => {
                        let already_collapsed = self
                            .sig_globals
                            .get(id)
                            .is_some_and(|info| self.model.signals[info.ir].net_driver.is_some());
                        (!already_collapsed && !grouped_members.contains(id))
                            .then_some((*id, crate::sim::ir::IrNetKind::Wire))
                    }
                    NetType::Wand | NetType::TriAnd => (!grouped_members.contains(id))
                        .then_some((*id, crate::sim::ir::IrNetKind::Wand)),
                    NetType::Wor | NetType::TriOr => (!grouped_members.contains(id))
                        .then_some((*id, crate::sim::ir::IrNetKind::Wor)),
                    NetType::Tri0 => (!grouped_members.contains(id))
                        .then_some((*id, crate::sim::ir::IrNetKind::Tri0)),
                    NetType::Tri1 => (!grouped_members.contains(id))
                        .then_some((*id, crate::sim::ir::IrNetKind::Tri1)),
                    NetType::Supply0 => (!grouped_members.contains(id))
                        .then_some((*id, crate::sim::ir::IrNetKind::Supply0)),
                    NetType::Supply1 => (!grouped_members.contains(id))
                        .then_some((*id, crate::sim::ir::IrNetKind::Supply1)),
                    _ => None,
                },
                _ => None,
            })
            .collect();

        let sinks = self.port_sink_candidates(nodes);
        let global_index = self.signal_global_index();
        // Plain nets (`nets/plain_nets.rs`) and port sinks read one walk of
        // the force statements, made on first use.
        let plain = self.plain_nets.enabled && !self.reads_sdf();
        let specify = if plain {
            self.specify_instances()
        } else {
            HashSet::new()
        };
        let targets = || {
            standalone
                .iter()
                .map(|(net, _)| *net)
                .chain(sinks.keys().copied())
                .collect::<HashSet<_>>()
        };
        let mut forced = None;
        let mut deferred = Vec::new();
        for &(net, kind) in &standalone {
            let sites = self.standalone_net_sites(net, nodes, writers)?;
            if let Some(sink) = sinks.get(&net).copied() {
                if self.port_sink_drivers_only_port(net, sink.port, &sites) {
                    deferred.push((net, kind, sites, sink));
                    continue;
                }
            }
            if plain && matches!(kind, crate::sim::ir::IrNetKind::Wire) {
                if let Some(target) = self.plain_net_target(net, &sites, &specify) {
                    let forced =
                        forced.get_or_insert_with(|| self.forced_nets(&targets(), &sinks, nodes));
                    if !forced.reaches(net) {
                        self.keep_plain_net(net, target);
                        continue;
                    }
                }
            }
            self.build_standalone_net_group(net, kind, sites, &global_index)?;
        }
        if !deferred.is_empty() {
            let forced = forced.unwrap_or_else(|| self.forced_nets(&targets(), &sinks, nodes));
            self.collapse_net_port_sinks(deferred, nodes, &forced)?;
        }
        Ok(())
    }

    /// The structural driver sites of a standalone net and their strengths,
    /// in node order.
    fn standalone_net_sites(
        &self,
        net: NodeId,
        nodes: &[NodeId],
        writers: &NetWriterIndex,
    ) -> Result<DriverSites, String> {
        self.standalone_net_sites_unlocated(net, nodes, writers)
            .map_err(|error| self.locate_error(net, error))
    }

    /// [`Self::standalone_net_sites`] before its failure is located.
    fn standalone_net_sites_unlocated(
        &self,
        net: NodeId,
        nodes: &[NodeId],
        writers: &NetWriterIndex,
    ) -> Result<DriverSites, String> {
        let shown = self.display_name(net);
        let member_set = HashSet::from([net]);
        let mut sites: HashMap<NodeId, (u8, u8)> = HashMap::new();
        for position in writers.candidates(&[net]) {
            let id = &nodes[position];
            if let Some(site) = self.clocking_net_site(*id, &member_set) {
                sites.insert(*id, site);
                continue;
            }
            match self.kind(*id) {
                NodeKind::ContAssign {
                    strength0,
                    strength1,
                    ..
                } => {
                    let Some(lhs) = self.node(*id).children.first().copied() else {
                        continue;
                    };
                    if self.nested_member_target(lhs, &member_set).is_some() {
                        self.reject_supply_drive_strength(*id, net, *strength0, *strength1)?;
                    }
                    // A hierarchical LHS that the owned database resolved to
                    // this net is a real driver identity and is admitted
                    // through the HierPath site below. The source-text
                    // fallback only rejects an unresolved top-self path
                    // (no owned target) so it cannot silently drop a driver.
                    // A member select of a local aggregate also has no
                    // signal, but its owned path resolves to that aggregate.
                    if matches!(
                        self.kind(lhs),
                        NodeKind::Expr(ExprKind::HierPath { refs, .. })
                            if refs.iter().all(Option::is_none)
                    ) && self.hier_path_signal(lhs).is_none()
                        && self.cont_assign_source_has_hier_lhs(*id, net)
                    {
                        return Err(format!(
                            "hierarchical continuous assignment to wired net `{shown}` is not supported"
                        ));
                    }
                    match self.member_write_kind(lhs, &member_set) {
                        MemberWrite::None => {
                            if matches!(self.kind(lhs), NodeKind::Expr(ExprKind::HierPath { .. }))
                                && self.member_write_base(lhs, &member_set).is_some()
                            {
                                let strengths =
                                    continuous_assignment_strengths(*strength0, *strength1, &shown)
                                        .map_err(|error| self.locate_error(*id, error))?;
                                sites.insert(*id, strengths);
                            } else if self.nested_member_target(lhs, &member_set).is_some() {
                                let strengths =
                                    continuous_assignment_strengths(*strength0, *strength1, &shown)
                                        .map_err(|error| self.locate_error(*id, error))?;
                                sites.insert(*id, strengths);
                            }
                        }
                        MemberWrite::Whole => {
                            sites.insert(
                                *id,
                                continuous_assignment_strengths(*strength0, *strength1, &shown)
                                    .map_err(|error| self.locate_error(*id, error))?,
                            );
                        }
                        MemberWrite::Select => {
                            let strengths =
                                continuous_assignment_strengths(*strength0, *strength1, &shown)
                                    .map_err(|error| self.locate_error(*id, error))?;
                            sites.insert(*id, strengths);
                        }
                    }
                }
                NodeKind::Stmt(StmtKind::Assign { blocking, .. }) => {
                    let Some(lhs) = self.node(*id).children.first().copied() else {
                        continue;
                    };
                    // A synchronous drive updates its clockvar's own
                    // driver slot, collected above.
                    if self.is_clocking_drive_lhs(lhs) {
                        continue;
                    }
                    if self.nested_member_target(lhs, &member_set).is_some() {
                        let form = if *blocking { "blocking" } else { "nonblocking" };
                        return Err(format!(
                            "procedural {form} assignment to wired net `{shown}` is not supported"
                        ));
                    }
                }
                NodeKind::Stmt(StmtKind::Force { .. })
                | NodeKind::Stmt(StmtKind::Release { .. }) => {}
                NodeKind::Gate {
                    prim_type,
                    strength0,
                    strength1,
                    ..
                } => {
                    if self
                        .gate_driven_terms(*id)
                        .into_iter()
                        .any(|term| self.nested_member_target(term, &member_set).is_some())
                    {
                        let strengths = gate_driver_strengths(
                            *prim_type,
                            *strength0,
                            *strength1,
                            &self.display_name(*id),
                        )?;
                        sites.insert(*id, strengths);
                    }
                }
                NodeKind::Port {
                    direction,
                    high,
                    low,
                    high_expr,
                    strength0,
                    strength1,
                    ..
                } => {
                    let target = match direction {
                        DbDirection::Input => self.port_child_target(*id, *low),
                        DbDirection::Output => high_expr.or(*high),
                        _ => None,
                    };
                    if target.is_some_and(|target| {
                        self.nested_member_target(target, &member_set).is_some()
                    }) {
                        sites.insert(
                            *id,
                            self.effective_port_driver_strengths(
                                *id, *strength0, *strength1, *low,
                            )?,
                        );
                    }
                }
                NodeKind::FuncCall { .. }
                    if self.task_actual_member_write(*id, &member_set).is_some() =>
                {
                    return Err(format!(
                        "function/task output/inout driving wired net `{shown}` is not supported"
                    ));
                }
                _ => {}
            }
        }
        let mut sites = sites.into_iter().collect::<Vec<_>>();
        sites.sort_by_key(|(id, _)| id.0);
        if sites.len() > LLG_MAX_NET_DRIVERS {
            return Err(format!(
                "wired net `{shown}` has {} continuous driver sites, exceeding the runtime driver-count range",
                sites.len()
            ));
        }
        Ok(sites)
    }

    /// Build the resolved group of one standalone net from its driver sites.
    fn build_standalone_net_group(
        &mut self,
        net: NodeId,
        kind: crate::sim::ir::IrNetKind,
        sites: DriverSites,
        global_index: &global_index::SignalGlobalIndex,
    ) -> Result<(), String> {
        let shown = self.display_name(net);
        let info = self
            .sig_globals
            .get(&net)
            .cloned()
            .ok_or_else(|| format!("wired net `{shown}` has no lowered scalar storage"))?;
        if info.real {
            return Err(format!("real-valued wired net `{shown}` is not supported"));
        }
        let propagation_delay = self.net_propagation_delay_for_members(
            std::slice::from_ref(&net),
            0,
            &shown,
            Some(self.model.net_groups.len()),
        )?;
        let name = format!("g_net_{}", self.model.net_groups.len());
        let group = self.model.net_groups.len();
        let initial_drivers = usize::from(sites.is_empty());
        self.model.net_groups.push(crate::sim::ir::IrNetGroup {
            c_name: name.clone(),
            width: info.width,
            signed: info.signed,
            kind,
            n_drivers: initial_drivers,
            driver_strengths: vec![(6, 6); initial_drivers],
            propagation_delay,
            propagation_segments: Vec::new(),
            starts_unknown: false,
            driven_runs: Vec::new(),
            runtime_delay: false,
            strength_view: None,
            silent_slots: 0,
            plain: false,
        });

        let old_global = info.global;
        let resolved = format!("{name}.resolved");
        if let Some(mapped) = self.sig_globals.get_mut(&net) {
            mapped.global = resolved.clone();
            mapped.net_driver = Some((name.clone(), 0));
        }
        if let Some(signal) = self.model.signals.get_mut(info.ir) {
            signal.c_name = resolved.clone();
            signal.net_driver = Some((group, 0));
            self.invalidate_signal_names();
        }
        self.retarget_signal_global(global_index, &old_global, &resolved, (&name, 0), false);

        if sites.is_empty() {
            let id = self.record_structural_driver(info.ir)?;
            self.insert_structural_driver_site((self.structural_site_owner(net), net, group), id);
        }

        for (source, strengths) in sites {
            let signal = self.add_structural_driver(group, source, strengths)?;
            self.record_wired_driver_site(source, signal);
        }
        Ok(())
    }

    /// Remember which slot a continuous assignment or a clocking output
    /// drives, so its writes target that slot instead of the net's own. A
    /// clockvar bound to an expression keeps only its structural slots: its
    /// drives reach them through [`Self::clocking_expression_drive_lhs`].
    fn record_wired_driver_site(&mut self, source: NodeId, signal: usize) {
        if matches!(self.kind(source), NodeKind::ContAssign { .. }) {
            self.wired_driver_sites.insert(source, signal);
        } else if self
            .db
            .clocking_var(source)
            .is_some_and(|var| var.source.is_some())
        {
            self.clocking_net_drivers.insert(source, signal);
        }
    }

    /// `lhs`, a drive target of a clockvar whose signal is a wired net, in
    /// the clockvar's own driver slot on that net.
    pub(in super::super) fn clocking_net_drive_lhs(&self, clockvar: NodeId, lhs: IrLhs) -> IrLhs {
        self.remap_structural_lhs(lhs, clockvar)
    }

    /// The drive target of a clockvar bound to an expression: `lhs`, the
    /// lowered lvalue the expression names, with each wired net in it
    /// retargeted to the clockvar's own driver slot on that net. The slot
    /// covers the net's width and the drive writes only the bits the
    /// expression selects, so the clocking driver resolves bitwise against
    /// the net's other drivers (SV 14.16); variables are written directly.
    ///
    /// Bits a port connection merged into a shared resolved net (A21-D5)
    /// are reached through their electrical bindings instead: each run of
    /// bits that one such net holds in ascending order becomes a select of
    /// the clockvar's slot on that net, MSB first.
    pub(in super::super) fn clocking_expression_drive_lhs(
        &self,
        clockvar: NodeId,
        expression: NodeId,
        lhs: IrLhs,
    ) -> Result<IrLhs, String> {
        let unsupported = || {
            crate::sim::codegen::error::located(
                &self.source_location(clockvar),
                format!(
                    "clocking output `{}` bound to this expression over port-merged net bits is \
                     not supported",
                    self.display_name(clockvar)
                ),
            )
        };
        let bindings = match self.alias_lvalue_bindings(clockvar, expression) {
            Ok(Some(bindings)) => bindings,
            Ok(None) => return Ok(self.remap_structural_lhs(lhs, clockvar)),
            // A concatenation that mixes merged bits with other lvalues maps
            // each operand on its own.
            Err(_) => {
                return self
                    .clocking_concatenation_drive_lhs(clockvar, expression, lhs)?
                    .ok_or_else(unsupported)
            }
        };
        // Bindings list the expression's bits MSB first, one per bit.
        let width = u32::try_from(bindings.len()).map_err(|_| unsupported())?;
        let mut runs: Vec<(usize, u32, u32)> = Vec::new();
        for (expected, (binding, position)) in (0..width).zip(&bindings) {
            if *position != expected {
                return Err(unsupported());
            }
            let (group, bit) = (binding.group(), binding.group_bit());
            match runs.last_mut() {
                Some((run_group, _, low))
                    if *run_group == group && bit.checked_add(1) == Some(*low) =>
                {
                    *low = bit;
                }
                _ => runs.push((group, bit, bit)),
            }
        }
        let mut parts = Vec::with_capacity(runs.len());
        for (group, high, low) in runs {
            let driver = self
                .structural_driver_signal(clockvar, group)
                .ok_or_else(unsupported)?;
            parts.push((
                IrLhs::Part(driver, i64::from(high), i64::from(low), false),
                high - low + 1,
            ));
        }
        if parts.len() == 1 {
            return Ok(parts.remove(0).0);
        }
        Ok(IrLhs::Stream {
            parts,
            width,
            slice: 1,
            direction: IrStreamDirection::LeftToRight,
        })
    }

    /// [`Self::clocking_expression_drive_lhs`] of each operand of a
    /// concatenation `expression` and its part of the lowered `lhs`, or
    /// `None` when `expression` is not a concatenation of `lhs`'s parts.
    fn clocking_concatenation_drive_lhs(
        &self,
        clockvar: NodeId,
        expression: NodeId,
        lhs: IrLhs,
    ) -> Result<Option<IrLhs>, String> {
        let NodeKind::Expr(ExprKind::Operation {
            op: Operation::Concat,
            reordered,
            operands,
            ..
        }) = self.kind(expression)
        else {
            return Ok(None);
        };
        let IrLhs::Stream {
            parts,
            width,
            slice,
            direction: IrStreamDirection::LeftToRight,
        } = lhs
        else {
            return Ok(None);
        };
        if parts.len() != operands.len() {
            return Ok(None);
        }
        let mut operands = operands.clone();
        if *reordered {
            operands.reverse();
        }
        let mut mapped = Vec::with_capacity(parts.len());
        for (operand, (part, part_width)) in operands.into_iter().zip(parts) {
            match self.clocking_expression_drive_lhs(clockvar, operand, part)? {
                IrLhs::Stream {
                    parts: inner,
                    direction: IrStreamDirection::LeftToRight,
                    ..
                } => mapped.extend(inner),
                part => mapped.push((part, part_width)),
            }
        }
        Ok(Some(IrLhs::Stream {
            parts: mapped,
            width,
            slice,
            direction: IrStreamDirection::LeftToRight,
        }))
    }

    /// The driver of a clocking output/inout whose signal, or the
    /// expression it is bound to, names a member of `member_set`. SV 14.16
    /// creates one (strong1, strong0) driver per such clockvar, initialized
    /// to 'z and updated only by synchronous drives, so the net keeps
    /// resolving it against its other drivers.
    fn clocking_net_site(&self, node: NodeId, member_set: &HashSet<NodeId>) -> Option<(u8, u8)> {
        let var = self.db.clocking_var(node)?;
        if !matches!(var.direction, DbDirection::Output | DbDirection::Inout) {
            return None;
        }
        // A clockvar bound to an expression over a member drives only the
        // member bits the expression selects, through a slot of its own on
        // each net the expression names.
        let target = var.source.unwrap_or(var.expression);
        self.nested_member_target(target, member_set)
            .map(|_| (6, 6))
    }

    /// Whether an assignment target names clocking members, i.e. the
    /// statement is a synchronous drive (SV 14.16).
    fn is_clocking_drive_lhs(&self, lhs: NodeId) -> bool {
        let mut targets = Vec::new();
        self.clocking_lhs_targets(lhs, &mut targets);
        !targets.is_empty()
    }

    /// The reason a candidate inout-net group cannot be supported, from a
    /// scan of every indexed write that may target its members. Constant packed
    /// selected continuous drivers are admitted; procedural and dynamic
    /// writes still fail closed.
    fn unsupported_member_write(
        &self,
        nodes: &[NodeId],
        writers: &NetWriterIndex,
        members: &[NodeId],
    ) -> Option<String> {
        let member_set: HashSet<NodeId> = members.iter().copied().collect();
        for position in writers.candidates(members) {
            let id = nodes[position];
            match self.kind(id) {
                NodeKind::ContAssign { .. } => {
                    let Some(lhs) = self.node(id).children.first().copied() else {
                        continue;
                    };
                    match self.member_write_kind(lhs, &member_set) {
                        MemberWrite::None | MemberWrite::Whole => {}
                        MemberWrite::Select => {
                            if !self.net_lvalue_selects_are_constant(lhs) {
                                return Some(format!(
                                    "dynamic bit/part/select LHS on member `{}`",
                                    self.display_name(
                                        self.member_write_base(lhs, &member_set).unwrap_or(lhs)
                                    )
                                ));
                            }
                        }
                    }
                }
                NodeKind::Stmt(StmtKind::Assign { blocking: true, .. }) => {
                    let Some(lhs) = self.node(id).children.first().copied() else {
                        continue;
                    };
                    match self.member_write_kind(lhs, &member_set) {
                        MemberWrite::None | MemberWrite::Whole => {}
                        MemberWrite::Select => {
                            return Some(format!(
                                "bit/part/select LHS on member `{}`",
                                self.display_name(
                                    self.member_write_base(lhs, &member_set).unwrap_or(lhs)
                                )
                            ))
                        }
                    }
                }
                NodeKind::Stmt(StmtKind::Assign {
                    blocking: false, ..
                }) => {
                    let Some(lhs) = self.node(id).children.first().copied() else {
                        continue;
                    };
                    if self.is_clocking_drive_lhs(lhs) {
                        continue;
                    }
                    if let Some(member) = self.member_write_base(lhs, &member_set) {
                        return Some(format!(
                            "nonblocking assignment to member `{}`",
                            self.display_name(member)
                        ));
                    }
                }
                NodeKind::FuncCall { is_task: true, .. } => {
                    if let Some(reason) = self.task_actual_member_write(id, &member_set) {
                        return Some(reason);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// How an assignment LHS touches a member set: not at all, as a whole
    /// signal, or through a packed select. Dynamic select validation is kept
    /// separate so the same classifier can be used by all driver scans.
    fn member_write_kind(&self, lhs: NodeId, member_set: &HashSet<NodeId>) -> MemberWrite {
        if let Some(expression) = self.modport_expression_target(lhs) {
            return self.member_write_kind(expression, member_set);
        }
        match self.kind(lhs) {
            NodeKind::Net { .. } if member_set.contains(&lhs) => MemberWrite::Whole,
            NodeKind::Expr(ExprKind::Ref { target }) => match target {
                Some(t) if member_set.contains(t) => MemberWrite::Whole,
                _ => MemberWrite::None,
            },
            NodeKind::Expr(
                ExprKind::BitSelect { .. }
                | ExprKind::PartSelect { .. }
                | ExprKind::IndexedPartSelect { .. }
                | ExprKind::ArraySelect { .. },
            ) => {
                if self.member_write_base(lhs, member_set).is_some() {
                    MemberWrite::Select
                } else {
                    MemberWrite::None
                }
            }
            _ => MemberWrite::None,
        }
    }

    /// The member (if any) a select chain or ref ultimately writes to.
    fn member_write_base(&self, node: NodeId, member_set: &HashSet<NodeId>) -> Option<NodeId> {
        if let Some(expression) = self.modport_expression_target(node) {
            return self.nested_member_target(expression, member_set);
        }
        match self.kind(node) {
            NodeKind::Net { .. } if member_set.contains(&node) => Some(node),
            NodeKind::Expr(ExprKind::Ref { target }) => target.as_ref().and_then(|target| {
                if member_set.contains(target) {
                    Some(*target)
                } else {
                    self.member_write_base(*target, member_set)
                }
            }),
            NodeKind::Expr(ExprKind::HierPath { .. }) => {
                let signal = self.hier_path_signal(node)?;
                sorted_node_set(member_set).into_iter().find_map(|member| {
                    self.signal_of(member)
                        .filter(|candidate| candidate.ir == signal.ir)
                        .map(|_| member)
                })
            }
            NodeKind::Expr(
                ExprKind::BitSelect { base, .. }
                | ExprKind::PartSelect { base, .. }
                | ExprKind::IndexedPartSelect { base, .. }
                | ExprKind::ArraySelect { base, .. },
            ) => self.member_write_base(*base, member_set),
            _ => None,
        }
    }

    /// Find a wired member anywhere inside an LHS-shaped expression.  This
    /// closes fail-closed checks for concatenations and other compound actuals
    /// that the supported direct/ref/select classifier intentionally ignores.
    fn nested_member_target(&self, node: NodeId, member_set: &HashSet<NodeId>) -> Option<NodeId> {
        if let Some(member) = self.member_write_base(node, member_set) {
            return Some(member);
        }
        // A select writes its base only; its index and range expressions are
        // reads (`mem[bus.addr] <= d` writes `mem`, not `bus.addr`).
        let reads: &[NodeId] = match self.kind(node) {
            NodeKind::Expr(ExprKind::BitSelect { index, .. }) => std::slice::from_ref(index),
            NodeKind::Expr(ExprKind::PartSelect { left, right, .. }) => &[*left, *right],
            NodeKind::Expr(ExprKind::IndexedPartSelect {
                base_expr,
                width_expr,
                ..
            }) => &[*base_expr, *width_expr],
            NodeKind::Expr(ExprKind::ArraySelect { indices, .. }) => indices,
            _ => &[],
        };
        self.node(node)
            .children
            .iter()
            .filter(|child| !reads.contains(child))
            .find_map(|child| self.nested_member_target(*child, member_set))
    }

    /// Whether a task call binds an output/inout formal to a member: those
    /// actuals become `sv4_t*` parameters in the emitted C and would write
    /// through the resolved cell, bypassing resolution.
    fn task_actual_member_write(
        &self,
        call: NodeId,
        member_set: &HashSet<NodeId>,
    ) -> Option<String> {
        let (name, is_task, callee) = match self.kind(call) {
            NodeKind::FuncCall {
                name,
                is_task,
                callee,
                ..
            } => (name.clone(), *is_task, *callee),
            _ => return None,
        };
        let inst = self.owning_inst(call)?;
        let (ft, callee_inst) = self.resolve_callee_env(inst, &name, is_task, callee).ok()?;
        let (_, _, formals) = self.func_info(ft, callee_inst).ok()?;
        let args: Vec<NodeId> = self.node(call).children.clone();
        for (idx, (io, is_out)) in formals.iter().enumerate() {
            if !*is_out {
                continue;
            }
            if let Some(arg) = args.get(idx) {
                if let Some(m) = self.nested_member_target(*arg, member_set) {
                    return Some(format!(
                        "task output/inout actual `{}` on member `{}`",
                        self.node(*io).name,
                        self.display_name(m)
                    ));
                }
            }
        }
        None
    }
}

/// The group bits `[low, high]` a source drives and the source bit of `low`,
/// when they are one contiguous range narrower than the group and the source
/// bits ascend with them.
fn narrow_contribution(mapped: &HashMap<u32, u32>, width: u32) -> Option<(u32, u32, u32)> {
    let low = *mapped.keys().min()?;
    let high = *mapped.keys().max()?;
    let span = high - low + 1;
    if span >= width || mapped.len() != span as usize {
        return None;
    }
    let source_low = mapped[&low];
    (low..=high)
        .all(|bit| source_low.checked_add(bit - low) == mapped.get(&bit).copied())
        .then_some((low, high, source_low))
}
