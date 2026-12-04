//! Aggregates.

use super::super::containers::PatternAssignmentKind;
use super::*;
use crate::sim::codegen::lowering::collection::native_values::{
    is_native_tag_path, native_tagged_equality, NativeEndpoint,
};
use crate::sim::ir::IrFixedValue;

mod columns;
mod copies;
pub(in crate::sim::codegen::lowering) use copies::AggregateSelection;

impl<'a> Codegen<'a> {
    /// Lower an assignment LHS: the pre-IR [`Self::analyze_lhs`] decisions
    /// converted to [`IrLhs`] (identical by construction during the seam
    /// transition; sub-expression codes ride along verbatim).
    pub(in super::super) fn lower_lhs(&mut self, path: &str, lhs: NodeId) -> Result<IrLhs, String> {
        // A target through a computed handle located after an effect of the
        // statement binds its view before its first selector (VM-D1).
        if let Some(bindings) = self.take_placed_interface_bindings(lhs) {
            let target = self.lower_lhs(path, lhs)?;
            return self
                .target_after_bindings(target, bindings)
                .map_err(|error| self.locate_error(lhs, error));
        }
        let lowered = self
            .with_interface_select(lhs, |this| this.lower_lhs_node(path, lhs))
            .map_err(|error| self.locate_error(lhs, error))?;
        // A plain net has no writer besides its continuous assignment.
        if self.plain_nets.any() {
            self.note_plain_net_lvalue(lhs, &lowered);
        }
        Ok(lowered)
    }

    /// [`Self::lower_lhs`] before its failure is located at `lhs`.
    fn lower_lhs_node(&mut self, path: &str, lhs: NodeId) -> Result<IrLhs, String> {
        if let Some(target) = self.assertion_local_lhs_target(lhs) {
            let binding = self
                .assertion_local_binding(target)?
                .ok_or_else(|| "local assertion variable is outside a sequence graph".to_owned())?;
            // A local formal of any direction is assignable like any other
            // local variable (16.8.2); its initialization is separate.
            return Ok(IrLhs::WholeRef {
                addr: format!("llg_sequence_local_addr(data, {}u)", binding.slot),
                width: binding.width,
                signed: binding.signed,
                two_state: binding.two_state,
                shortreal: false,
            });
        }
        if let Some(lhs) = self.assertion_local_select_lhs(path, lhs)? {
            return Ok(lhs);
        }
        let mut clocking_targets = Vec::new();
        let all_clocking = self.clocking_lhs_targets(lhs, &mut clocking_targets);
        if !clocking_targets.is_empty() {
            if !all_clocking {
                return Err(format!(
                    "clocking output/inout concatenations cannot mix ordinary targets in `{path}`"
                ));
            }
            if let Some(target) = clocking_targets.iter().find(|target| {
                self.db
                    .clocking_var(**target)
                    .is_some_and(|var| matches!(var.direction, DbDirection::Input))
            }) {
                return Err(format!(
                    "clocking input member `{}` is read-only in `{path}`",
                    self.node(*target).name
                ));
            }
        }
        if let Some(target) = self.capture_target(lhs) {
            let binding = self
                .capture_binding(target)
                .expect("capture target must have a binding");
            return Ok(IrLhs::WholeRef {
                addr: format!("&{}", Codegen::capture_local_name(binding.storage)),
                width: binding.local.width,
                signed: binding.local.signed,
                two_state: binding.local.two_state,
                shortreal: false,
            });
        }
        if let Some(lhs) = self.virtual_interface_member_lhs(path, lhs)? {
            return Ok(lhs);
        }
        if let Some(lhs) = self.class_field_lhs(path, lhs)? {
            return Ok(lhs);
        }
        if !clocking_targets.is_empty() {
            if let Some(lhs) = self.clocking_expression_target_lhs(path, lhs)? {
                return Ok(lhs);
            }
        }
        let lh = self.analyze_lhs(path, lhs)?;
        let lh = self.lhs_to_ir(lh)?;
        // A select of a clockvar whose signal is a wired net names the net;
        // the drive belongs in the clockvar's own driver slot (SV 14.16).
        if let [target] = clocking_targets.as_slice() {
            if self.clocking_net_driver_info(*target).is_some() {
                return Ok(self.clocking_net_drive_lhs(*target, lh));
            }
        }
        Ok(lh)
    }

    pub(in super::super) fn lower_packed_aggregate_pattern(
        &mut self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
        op: Operation,
    ) -> Result<Option<IrExpr>, String> {
        if self.assignment_pattern_operands(path, rhs)?.is_none() {
            return Ok(None);
        }
        let target = match self.kind(lhs) {
            NodeKind::Expr(ExprKind::Ref {
                target: Some(target),
            }) => *target,
            NodeKind::Var { .. } => lhs,
            _ => return Ok(None),
        };
        let Some(layout) = self.db.aggregate_layout(target) else {
            return Ok(None);
        };
        if !matches!(
            layout.kind,
            AggregateKind::PackedStruct | AggregateKind::PackedUnion
        ) {
            return Ok(None);
        }
        if op != Operation::Assignment {
            return Err(format!(
                "compound assignment of packed aggregate pattern in `{path}` is not supported"
            ));
        }
        Ok(Some(
            self.lower_packed_aggregate_pattern_value(path, rhs, layout)?,
        ))
    }

    pub(in super::super) fn lower_packed_aggregate_pattern_value(
        &mut self,
        path: &str,
        rhs: NodeId,
        layout: &crate::core::db::AggregateLayout,
    ) -> Result<IrExpr, String> {
        let values = self.aggregate_pattern_values(path, rhs, layout)?;
        let mut members = Vec::with_capacity(values.len());
        for (member_index, value_node) in values {
            let member = layout.members.get(member_index).ok_or_else(|| {
                format!("aggregate pattern member index {member_index} is out of bounds")
            })?;
            let width = member.ty.width.ok_or_else(|| {
                format!(
                    "packed member `{}` has unresolved width in `{path}`",
                    member.name
                )
            })?;
            let value = if let Some(nested) = member.aggregate_layout() {
                if self
                    .assignment_pattern_operands(path, value_node)?
                    .is_some()
                {
                    if !matches!(
                        nested.kind,
                        AggregateKind::PackedStruct | AggregateKind::PackedUnion
                    ) {
                        return Err(format!(
                            "nested unpacked aggregate member `{}` in `{path}` is not supported",
                            member.name
                        ));
                    }
                    self.lower_packed_aggregate_pattern_value(path, value_node, nested)?
                } else {
                    self.lower_expr(path, value_node)?
                }
            } else {
                self.lower_expr(path, value_node)?
            };
            members.push(ir_to_storage(
                value,
                width,
                member.ty.signed,
                member.two_state,
            )?);
        }
        let value = if layout.kind == AggregateKind::PackedUnion {
            members
                .into_iter()
                .next()
                .ok_or_else(|| format!("packed union assignment pattern is empty in `{path}`"))?
        } else {
            let width = members
                .iter()
                .try_fold(0u32, |total, member| total.checked_add(member.width()));
            let width = width.ok_or_else(|| {
                format!("packed aggregate assignment pattern width overflows in `{path}`")
            })?;
            IrExpr::new(IrExprKind::Concat { parts: members }, width, false, None)
        };
        Ok(value)
    }

    /// The operand of a cast to its own unpacked aggregate type
    /// (`T'(e)` where `e` already has type `T`, such as an overload result
    /// selected by the cast, IEEE 1800-2009 11.11). Such a cast changes no
    /// value (6.24.1), so it is not a bit-stream cast; any other node is
    /// returned unchanged.
    pub(in super::super) fn identity_unpacked_cast_operand(&self, node: NodeId) -> NodeId {
        let NodeKind::Expr(ExprKind::Cast { operand, .. }) = self.kind(node) else {
            return node;
        };
        let (Some(target), Some(source)) = (
            self.db.type_descriptor(node),
            self.db.type_descriptor(*operand),
        ) else {
            return node;
        };
        if target.id == source.id
            && matches!(&target.shape, TypeShape::Aggregate(layout)
                if !matches!(layout.kind, AggregateKind::PackedStruct | AggregateKind::PackedUnion))
        {
            return self.identity_unpacked_cast_operand(*operand);
        }
        node
    }

    pub(in super::super) fn lower_unpacked_aggregate_assignment(
        &mut self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
        nba: bool,
        op: Operation,
    ) -> Result<Option<IrStmt>, String> {
        self.lower_unpacked_aggregate_assignment_unlocated(path, lhs, rhs, nba, op)
            .map_err(|error| self.locate_error(lhs, error))
    }

    /// [`Self::lower_unpacked_aggregate_assignment`] before its failure is located.
    fn lower_unpacked_aggregate_assignment_unlocated(
        &mut self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
        nba: bool,
        op: Operation,
    ) -> Result<Option<IrStmt>, String> {
        let rhs = self.identity_unpacked_cast_operand(rhs);
        if matches!(self.kind(rhs), NodeKind::Expr(ExprKind::Cast { .. }))
            && self.is_dynamic_member_record(lhs)
            && self
                .query_descriptor(rhs)
                .is_some_and(|descriptor| matches!(descriptor.shape, TypeShape::Aggregate(_)))
        {
            return Err(format!(
                "bit-stream cast into a struct with string or resizable members is not supported in `{path}`"
            ));
        }
        if let Some(statement) = self.lower_native_value_assignment(path, lhs, rhs, nba, op)? {
            return Ok(Some(statement));
        }
        let kind = if nba {
            PatternAssignmentKind::Nonblocking
        } else {
            PatternAssignmentKind::Blocking
        };
        if let Some(statement) =
            self.lower_p30_pattern_lvalue_assignment(path, lhs, rhs, kind, op)?
        {
            return Ok(Some(statement));
        }
        if let Some(statement) = self.lower_column_record_assignment(path, lhs, rhs, nba, op)? {
            return Ok(Some(statement));
        }
        if op == Operation::Assignment
            && self.query_descriptor(lhs).is_some_and(|descriptor| {
                matches!(
                    descriptor.shape,
                    TypeShape::FixedArray { .. } | TypeShape::Aggregate(_)
                )
            })
        {
            if let Some(target) = self.fixed_activation_lhs(path, lhs)? {
                let value = self.lower_expr(path, rhs)?;
                return Ok(Some(IrStmt::Assign {
                    lhs: target,
                    rhs: value,
                    nba,
                }));
            }
        }
        let lhs_aggregate = self.unpacked_aggregate_info(lhs);
        let rhs_aggregate = self.unpacked_aggregate_info(rhs);
        let lhs_sub = self.resolve_unpacked_aggregate(lhs);
        let rhs_sub = self.resolve_unpacked_aggregate(rhs);
        let rhs_is_pattern = self.assignment_pattern_operands(path, rhs)?.is_some();
        if lhs_aggregate.is_none() && rhs_aggregate.is_none() && lhs_sub.is_none() {
            // Not an aggregate destination: packed patterns and every other
            // assignment shape keep their existing lowering.
            return Ok(None);
        }
        if let Some(selection) = &lhs_sub {
            if rhs_sub.is_none()
                && !rhs_is_pattern
                && (matches!(self.kind(rhs), NodeKind::FuncCall { .. })
                    || self.fixed_activation_read(path, rhs)?.is_some())
            {
                let value = self.lower_expr(path, rhs)?;
                return self
                    .assign_packed_subaggregate(path, selection, value, nba, op)
                    .map(Some);
            }
            if matches!(&selection.descriptor.shape, TypeShape::Aggregate(layout)
                if matches!(layout.kind, AggregateKind::PackedStruct | AggregateKind::PackedUnion))
                && rhs_sub.is_none()
            {
                let value = match &selection.descriptor.shape {
                    TypeShape::Aggregate(layout) if rhs_is_pattern => {
                        self.lower_packed_aggregate_pattern_value(path, rhs, layout)?
                    }
                    _ => self.lower_expr(path, rhs)?,
                };
                return self
                    .assign_packed_subaggregate(path, selection, value, nba, op)
                    .map(Some);
            }
        }
        if rhs_is_pattern {
            return Ok(Some(
                self.lower_unpacked_pattern_assignment(path, lhs, rhs, nba, op)?,
            ));
        }
        if lhs_aggregate.is_none() || (rhs_aggregate.is_none() && rhs_sub.is_some()) {
            // Either side may denote a selected sub-value. The enclosing root
            // locates storage, but the selected descriptor determines its type.
            let lhs_selection = lhs_sub.ok_or_else(|| {
                format!("unpacked aggregate used as a scalar assignment RHS in `{path}`")
            })?;
            let rhs_selection = rhs_sub.ok_or_else(|| {
                format!("unpacked aggregate used as a scalar assignment LHS in `{path}`")
            })?;
            return Ok(Some(self.lower_unpacked_subaggregate_copy(
                path,
                &lhs_selection,
                &rhs_selection,
                nba,
                op,
            )?));
        }
        let (lhs_target, lhs_aggregate) = lhs_aggregate.expect("whole aggregate destination");
        let bitstream_cast_operand = match self.kind(rhs) {
            NodeKind::Expr(ExprKind::Cast { operand, .. }) => Some(*operand),
            _ => None,
        };
        let bitstream_cast_target = bitstream_cast_operand.is_some()
            && self.query_descriptor(rhs).is_some_and(|descriptor| {
                matches!(
                    descriptor.shape,
                    TypeShape::Aggregate(ref layout)
                        if matches!(
                            layout.kind,
                            AggregateKind::UnpackedStruct | AggregateKind::UnpackedUnion
                        )
                )
            });
        if bitstream_cast_target {
            if op != Operation::Assignment {
                return Err(format!(
                    "compound assignment of unpacked aggregate bit-stream cast in `{path}` is not supported"
                ));
            }
            if lhs_aggregate.kind == AggregateKind::UnpackedUnion {
                return Err(format!(
                    "unpacked union bit-stream destination is not supported in `{path}`"
                ));
            }
            let operand = bitstream_cast_operand.expect("bit-stream cast has an operand");
            let source = match self.lower_bitstream_source(path, operand)? {
                Some(value) => value,
                None => self.lower_expr(path, operand)?,
            };
            if source.is_real() {
                return Err(format!(
                    "real bit-stream source cannot initialize an unpacked aggregate in `{path}`"
                ));
            }
            let total_width = lhs_aggregate
                .leaves
                .iter()
                .try_fold(0u32, |width, leaf| {
                    leaf.object
                        .is_none()
                        .then_some(())
                        .and_then(|_| width.checked_add(leaf.member.ty.width?))
                })
                .ok_or_else(|| {
                    format!("unpacked aggregate bit-stream width is unresolved in `{path}`")
                })?;
            if source.width != total_width {
                return Err(format!(
                    "bit-stream cast source is {} bits but unpacked aggregate destination requires {} in `{path}`",
                    source.width, total_width
                ));
            }
            let source_name = format!("_bitstream_agg_{}_{}", lhs_target.0, rhs.0);
            let source_width = source.width;
            let source_signed = source.signed;
            let captured = IrExpr::new(
                IrExprKind::LocalRead(source_name.clone()),
                source_width,
                source_signed,
                None,
            );
            // Keep one explicit capture so a source with side effects is
            // evaluated exactly once before any member write.
            let mut captures = vec![IrStmt::DeclLocal {
                name: source_name.clone(),
                width: source_width,
                signed: source_signed,
                init: Some(Box::new(source)),
                two_state: false,
            }];
            let mut offsets = Vec::with_capacity(lhs_aggregate.leaves.len());
            let mut right = 0u32;
            for leaf in lhs_aggregate.leaves.iter().rev() {
                let width = leaf.member.ty.width.ok_or_else(|| {
                    format!(
                        "unpacked member `{}` has unresolved width",
                        leaf.member.name
                    )
                })?;
                offsets.push((leaf, right, width));
                right = right.checked_add(width).ok_or_else(|| {
                    format!("unpacked aggregate bit-stream offset overflows in `{path}`")
                })?;
            }
            offsets.reverse();
            for (leaf, right, width) in offsets {
                let value = IrExpr::new(
                    IrExprKind::PartSel {
                        base: Box::new(captured.clone()),
                        left: i64::from(right + width - 1),
                        right: i64::from(right),
                    },
                    width,
                    false,
                    None,
                );
                let lhs = self.aggregate_leaf_lhs(leaf)?;
                let rhs = apply_lhs_assignment_context(&self.model, &lhs, value);
                captures.push(IrStmt::Assign { lhs, rhs, nba });
            }
            return Ok(Some(IrStmt::Block(captures)));
        }
        if lhs_aggregate.kind == AggregateKind::UnpackedStruct
            && matches!(self.kind(rhs), NodeKind::Expr(ExprKind::Constant { .. }))
            && lhs_aggregate
                .leaves
                .iter()
                .all(|leaf| leaf.path.len() == 1 && leaf.signal.is_some())
        {
            // The frontend folds constant unpacked-structure assignment patterns
            // to one integral payload. Recover the positional member values
            // from the standard first-member-most-significant layout.
            let total_width = lhs_aggregate
                .leaves
                .iter()
                .try_fold(0u32, |width, member| {
                    width.checked_add(member.member.ty.width?)
                })
                .ok_or_else(|| format!("unpacked struct pattern width overflow in `{path}`"))?;
            let packed = IrExpr::convert_to(self.lower_expr(path, rhs)?, total_width, false);
            let mut right = 0u32;
            let mut values = Vec::with_capacity(lhs_aggregate.leaves.len());
            for member in lhs_aggregate.leaves.iter().rev() {
                let width = member.member.ty.width.ok_or_else(|| {
                    format!(
                        "unpacked member `{}` has unresolved width",
                        member.member.name
                    )
                })?;
                values.push((member, right, width));
                right = right.checked_add(width).ok_or_else(|| {
                    format!("unpacked struct pattern offset overflow in `{path}`")
                })?;
            }
            values.reverse();
            let mut assignments = Vec::with_capacity(values.len());
            for (left, right, width) in values {
                let value = IrExpr::new(
                    IrExprKind::PartSel {
                        base: Box::new(packed.clone()),
                        left: i64::from(right + width - 1),
                        right: i64::from(right),
                    },
                    width,
                    false,
                    None,
                );
                let lhs = self.aggregate_leaf_lhs(left)?;
                let value = apply_lhs_assignment_context(&self.model, &lhs, value);
                assignments.push(IrStmt::Assign {
                    lhs,
                    rhs: value,
                    nba,
                });
            }
            return Ok(Some(IrStmt::Block(assignments)));
        }
        let (rhs_target, rhs_aggregate) = rhs_aggregate.ok_or_else(|| {
            format!("unpacked aggregate used as a scalar assignment LHS in `{path}`")
        })?;
        if op != Operation::Assignment {
            return Err(format!(
                "compound assignment of unpacked aggregates in `{path}` is not supported"
            ));
        }
        let same_type_identity = match (
            lhs_aggregate.type_identity.as_deref(),
            rhs_aggregate.type_identity.as_deref(),
        ) {
            (Some(left), Some(right)) => left == right,
            (None, None) => lhs_target == rhs_target,
            _ => false,
        };
        let compatible = same_type_identity
            && lhs_aggregate.kind == rhs_aggregate.kind
            && lhs_aggregate.members.len() == rhs_aggregate.members.len()
            && lhs_aggregate
                .members
                .iter()
                .zip(&rhs_aggregate.members)
                .all(|(left, right)| {
                    left.member.name == right.member.name
                        && left.member.descriptor == right.member.descriptor
                });
        if !compatible {
            return Err(format!(
                "assignment between incompatible unpacked aggregate types `{}` and `{}` in `{path}`",
                self.node(lhs_target).name,
                self.node(rhs_target).name
            ));
        }
        if lhs_aggregate.kind == AggregateKind::UnpackedUnion {
            let lhs = lhs_aggregate.leaves.first().ok_or_else(|| {
                format!(
                    "unpacked union `{}` has no members",
                    self.node(lhs_target).name
                )
            })?;
            let rhs = rhs_aggregate.leaves.first().ok_or_else(|| {
                format!(
                    "unpacked union `{}` has no members",
                    self.node(rhs_target).name
                )
            })?;
            if let (Some(lhs_signal), Some(rhs_signal)) = (&lhs.signal, &rhs.signal) {
                return Ok(Some(IrStmt::Assign {
                    lhs: self.reference_lhs(IrLhs::Whole(lhs_signal.ir))?,
                    rhs: self.signal_read_expr(rhs_signal)?,
                    nba,
                }));
            }
            return Err(format!(
                "unpacked union `{}` has no packed storage in `{path}`",
                self.node(lhs_target).name
            ));
        }
        let mut assignments = Vec::with_capacity(lhs_aggregate.leaves.len());
        for left in &lhs_aggregate.leaves {
            let right = rhs_aggregate
                .leaves
                .iter()
                .find(|right| right.path == left.path)
                .ok_or_else(|| {
                    format!(
                        "aggregate member path `{}` is missing from assignment source in `{path}`",
                        aggregate_path_suffix(&left.path)
                    )
                })?;
            if let Some(statements) = self.member_column_copy(left, right, nba) {
                assignments.extend(statements);
                continue;
            }
            if let (Some(lhs), Some(rhs)) = (&left.container, &right.container) {
                // SV 7.6: a queue, dynamic or associative member is copied
                // by value into the destination's own container.
                if nba {
                    assignments.push(IrStmt::Container(Box::new(
                        IrContainerStmt::ContainerNonblocking {
                            target: Some(lhs.ir),
                            src: rhs.ir,
                            delay: None,
                        },
                    )));
                    continue;
                }
                assignments.push(IrStmt::Container(Box::new(IrContainerStmt::Copy {
                    dst: lhs.ir,
                    src: rhs.ir,
                })));
                continue;
            }
            if let (Some(lhs_object), Some(rhs_object)) = (left.object, right.object) {
                let lhs_object = self.reference_object(lhs_object);
                let rhs_object = self.reference_object(rhs_object);
                if nba {
                    // Each queued leaf owns an issue-time copy of its source.
                    let value = match self.model.objects[rhs_object].ty {
                        IrObjectType::String => {
                            NativeNbaValue::String(IrStringExpr::Read(rhs_object))
                        }
                        _ => NativeNbaValue::Chandle(IrChandleExpr::Read(rhs_object)),
                    };
                    assignments.push(self.object_leaf_nba(path, lhs_object, value)?);
                    continue;
                }
                let operation = match self.model.objects[lhs_object].ty {
                    IrObjectType::String => {
                        IrObjectStmt::StringAssign(lhs_object, IrStringExpr::Read(rhs_object))
                    }
                    IrObjectType::Chandle => {
                        IrObjectStmt::ChandleAssign(lhs_object, IrChandleExpr::Read(rhs_object))
                    }
                    IrObjectType::Semaphore => {
                        IrObjectStmt::ChandleAssign(lhs_object, IrChandleExpr::Read(rhs_object))
                    }
                    IrObjectType::Process => {
                        return Err(format!(
                            "process aggregate member assignment is not supported in `{path}`"
                        ));
                    }
                };
                assignments.push(IrStmt::Object(Box::new(operation)));
                continue;
            }
            let lhs = self.aggregate_leaf_lhs(left)?;
            let mut value = self.aggregate_leaf_read(right)?;
            if right.member.two_state && !value.is_real() {
                value = IrExpr::to_two_state(value);
            }
            let value = apply_lhs_assignment_context(&self.model, &lhs, value);
            assignments.push(IrStmt::Assign {
                lhs,
                rhs: value,
                nba,
            });
        }
        Ok(Some(IrStmt::Block(assignments)))
    }

    /// Lower an unpacked aggregate assignment pattern.  A whole aggregate
    /// destination resolves pattern member names against its captured layout;
    /// a nested destination (an array element or nested struct member)
    /// resolves against the recursive descriptor at that path so one walker
    /// serves both.  Source expressions are staged before any destination
    /// write so overlapping or side-effecting values evaluate exactly once.
    fn assign_packed_subaggregate(
        &mut self,
        path: &str,
        selection: &copies::AggregateSelection,
        value: IrExpr,
        nba: bool,
        op: Operation,
    ) -> Result<IrStmt, String> {
        if op != Operation::Assignment {
            return Err(format!(
                "compound assignment to an aggregate member in `{path}` requires a packed lvalue"
            ));
        }
        let width = Self::fixed_descriptor_width(&selection.descriptor)
            .ok_or_else(|| format!("packed member width is unresolved in `{path}`"))?;
        let name = self.new_fn_name(path, "packed_member_value");
        let value = ir_to_storage(value, width, selection.descriptor.info.signed, false)?;
        let mut body = vec![IrStmt::DeclLocal {
            name: name.clone(),
            width,
            signed: value.signed,
            two_state: false,
            init: Some(Box::new(value)),
        }];
        let mut remaining = width;
        for leaf in selection
            .storage
            .leaves
            .iter()
            .filter(|leaf| leaf.path.starts_with(&selection.prefix))
        {
            let leaf_width = leaf
                .member
                .ty
                .width
                .ok_or_else(|| format!("packed leaf has no width in `{path}`"))?;
            remaining = remaining
                .checked_sub(leaf_width)
                .ok_or_else(|| format!("packed member layout exceeds its width in `{path}`"))?;
            let value = IrExpr::new(
                IrExprKind::PartSel {
                    base: Box::new(IrExpr::new(
                        IrExprKind::LocalRead(name.clone()),
                        width,
                        false,
                        None,
                    )),
                    left: i64::from(remaining + leaf_width - 1),
                    right: i64::from(remaining),
                },
                leaf_width,
                false,
                None,
            );
            body.push(IrStmt::Assign {
                lhs: self.aggregate_leaf_lhs(leaf)?,
                rhs: value,
                nba,
            });
        }
        if remaining != 0 {
            return Err(format!("packed member layout is incomplete in `{path}`"));
        }
        Ok(IrStmt::Block(body))
    }

    fn lower_unpacked_pattern_assignment(
        &mut self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
        nba: bool,
        op: Operation,
    ) -> Result<IrStmt, String> {
        if op != Operation::Assignment {
            return Err(format!(
                "compound assignment of unpacked aggregate pattern in `{path}` is not supported"
            ));
        }
        let Some((target, aggregate)) = self.unpacked_aggregate_info(lhs) else {
            return self.lower_unpacked_subaggregate_pattern(path, lhs, rhs, nba);
        };
        let layout = self.db.aggregate_layout(target).ok_or_else(|| {
            format!(
                "unpacked aggregate `{}` in `{path}` has no captured layout",
                self.node(target).name
            )
        })?;
        let mut values = Vec::new();
        self.pattern_stops = aggregate
            .leaves
            .iter()
            .filter(|leaf| leaf.container.is_some())
            .map(|leaf| leaf.path.clone())
            .collect();
        let flattened = self.aggregate_pattern_leaf_values(path, rhs, layout, &[], &mut values);
        self.pattern_stops.clear();
        flattened?;
        self.assign_unpacked_pattern_values(path, target, &aggregate, values, nba)
    }

    /// Resolve a pattern whose destination is a sub-value of an unpacked
    /// aggregate (for example `s.items[0]`).  The declaration-relative path
    /// keeps the destination prefix separate from the pattern leaf paths.
    fn lower_unpacked_subaggregate_pattern(
        &mut self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
        nba: bool,
    ) -> Result<IrStmt, String> {
        let (target, prefix) = self.unpacked_path_for_expr(lhs).ok_or_else(|| {
            format!("unpacked aggregate pattern destination in `{path}` has no captured storage")
        })?;
        let aggregate = self
            .unpacked_aggregates
            .get(&target)
            .cloned()
            .ok_or_else(|| {
                format!("unpacked aggregate pattern destination in `{path}` has no captured leaves")
            })?;
        let root = self.query_descriptor(target).cloned().ok_or_else(|| {
            format!(
                "unpacked aggregate `{}` in `{path}` has no recursive type descriptor",
                self.node(target).name
            )
        })?;
        let descriptor = Self::descriptor_at_path(&root, &prefix).ok_or_else(|| {
            format!(
                "unpacked aggregate pattern destination in `{path}` has no matching recursive type"
            )
        })?;
        let mut values = Vec::new();
        self.pattern_stops = aggregate
            .leaves
            .iter()
            .filter(|leaf| leaf.container.is_some())
            .map(|leaf| leaf.path.clone())
            .collect();
        let flattened =
            self.aggregate_descriptor_pattern_values(path, rhs, &descriptor, &prefix, &mut values);
        self.pattern_stops.clear();
        flattened?;
        self.assign_unpacked_pattern_values(path, target, &aggregate, values, nba)
    }

    fn assign_unpacked_pattern_values(
        &mut self,
        path: &str,
        target: NodeId,
        aggregate: &UnpackedAggregateInfo,
        values: Vec<(Vec<AggregatePathPart>, NodeId)>,
        nba: bool,
    ) -> Result<IrStmt, String> {
        let mut assignments = Vec::with_capacity(values.len());
        let mut captures = Vec::new();
        let mut captured = HashMap::<NodeId, (String, u32, bool)>::new();
        // Container members are written in place, so a pattern must not read
        // another container member it also writes (SV 10.9 reads every
        // source before writing).
        let written_containers: Vec<usize> = values
            .iter()
            .filter_map(|(member_path, _)| {
                aggregate
                    .leaves
                    .iter()
                    .find(|leaf| &leaf.path == member_path)
                    .and_then(|leaf| leaf.container.as_ref())
                    .map(|container| container.ir)
            })
            .collect();
        for (member_path, value_node) in values {
            let Some(left) = aggregate
                .leaves
                .iter()
                .find(|leaf| leaf.path == member_path)
            else {
                // A whole nested record or member array item copies leaf by
                // leaf; its sources join the pattern's captures.
                let source = self.resolve_unpacked_aggregate(value_node);
                let descriptor = self
                    .query_descriptor(target)
                    .and_then(|root| Self::descriptor_at_path(root, &member_path));
                let Some(descriptor) = descriptor else {
                    return Err(format!(
                        "aggregate pattern path `{}` has no destination in `{path}`",
                        aggregate_path_suffix(&member_path)
                    ));
                };
                let Some(source) = source else {
                    // A record taken from a call, conditional or container
                    // element is built into a temporary with the captures,
                    // then copied leaf by leaf with the writes.
                    let destination =
                        NativeEndpoint::Module(Box::new(copies::AggregateSelection {
                            root: target,
                            prefix: member_path.clone(),
                            descriptor: descriptor.clone(),
                            storage: aggregate.clone(),
                        }));
                    let Some((temporary, fill)) = self.native_value_of(path, value_node)? else {
                        return Err(format!(
                            "aggregate pattern path `{}` has no destination in `{path}`",
                            aggregate_path_suffix(&member_path)
                        ));
                    };
                    let source = NativeEndpoint::Value {
                        value: temporary,
                        prefix: Vec::new(),
                    };
                    captures.extend(fill);
                    assignments.push(self.native_transfer(path, &destination, &source, nba)?);
                    continue;
                };
                let destination = copies::AggregateSelection {
                    root: target,
                    prefix: member_path,
                    descriptor,
                    storage: aggregate.clone(),
                };
                let (sources, writes) =
                    self.unpacked_subaggregate_copy_parts(path, &destination, &source, nba)?;
                captures.extend(sources);
                assignments.extend(writes);
                continue;
            };
            if let Some(container) = &left.container {
                if nba {
                    // The member's value is copied now and replaces it at
                    // commit (SV 10.4.2).
                    let temporary = self.container_temporary_like(container.ir);
                    self.model.containers[temporary].initial_size = None;
                    captures.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(
                        temporary,
                    ))));
                    captures
                        .push(self.lower_container_into(path, value_node, temporary, value_node)?);
                    assignments.push(IrStmt::Container(Box::new(
                        IrContainerStmt::ContainerNonblocking {
                            target: Some(container.ir),
                            src: temporary,
                            delay: None,
                        },
                    )));
                    continue;
                }
                if let Some(source) = self.container_of(value_node) {
                    if source.ir != container.ir && written_containers.contains(&source.ir) {
                        return Err(format!(
                            "assignment pattern in `{path}` reads container member storage it also writes"
                        ));
                    }
                }
                assignments.push(self.lower_container_into(
                    path,
                    value_node,
                    container.ir,
                    value_node,
                )?);
                continue;
            }
            if let Some(index) = left.object {
                if nba {
                    let value = match self.model.objects[index].ty {
                        IrObjectType::String => {
                            NativeNbaValue::String(self.lower_string(path, value_node)?)
                        }
                        _ => NativeNbaValue::Chandle(self.lower_chandle(path, value_node)?),
                    };
                    assignments.push(self.object_leaf_nba(path, index, value)?);
                    continue;
                }
                // Every source is read before any leaf is written, so a
                // pattern that reads its own destination (`r = '{r.b, r.a}`)
                // sees the old members (SV 10.9).
                let name = format!("_aggo{}_{}", target.0, assignments.len());
                let operation = match self.model.objects[index].ty {
                    IrObjectType::String => {
                        let value = self.lower_string(path, value_node)?;
                        let value = if matches!(value, IrStringExpr::Literal(_)) {
                            value
                        } else {
                            captures.push(IrStmt::DeclString {
                                name: name.clone(),
                                init: Some(value),
                            });
                            IrStringExpr::LocalRead(name)
                        };
                        IrObjectStmt::StringAssign(index, value)
                    }
                    IrObjectType::Chandle | IrObjectType::Semaphore => {
                        let value = self.lower_chandle(path, value_node)?;
                        let value = if matches!(value, IrChandleExpr::Null) {
                            value
                        } else {
                            captures.push(IrStmt::Object(Box::new(
                                IrObjectStmt::ChandleDeclareLocal(name.clone(), Some(value)),
                            )));
                            IrChandleExpr::LocalRead(name)
                        };
                        IrObjectStmt::ChandleAssign(index, value)
                    }
                    IrObjectType::Process => {
                        return Err(format!(
                            "process aggregate member assignment is not supported in `{path}`"
                        ));
                    }
                };
                assignments.push(IrStmt::Object(Box::new(operation)));
                continue;
            }
            let lhs = self.aggregate_leaf_lhs(left)?;
            let value = if let Some((name, width, signed)) = captured.get(&value_node) {
                IrExpr::new(IrExprKind::LocalRead(name.clone()), *width, *signed, None)
            } else {
                let source = self.lower_expr(path, value_node)?;
                let name = format!("_agg{}_{}", target.0, value_node.0);
                let (width, signed) = (source.width, source.signed);
                captures.push(IrStmt::DeclLocal {
                    name: name.clone(),
                    width,
                    signed,
                    two_state: false,
                    init: Some(Box::new(source)),
                });
                captured.insert(value_node, (name.clone(), width, signed));
                IrExpr::new(IrExprKind::LocalRead(name), width, signed, None)
            };
            let value = apply_lhs_assignment_context(&self.model, &lhs, value);
            assignments.push(IrStmt::Assign {
                lhs,
                rhs: value,
                nba,
            });
        }
        captures.extend(assignments);
        Ok(IrStmt::Block(captures))
    }

    /// Walk a recursive type descriptor by an aggregate path.  Atom and
    /// handle leaves have no further shape, so a path that descends past them
    /// is not a pattern destination.
    pub(in crate::sim::codegen::lowering) fn descriptor_at_path(
        descriptor: &TypeDescriptor,
        path: &[AggregatePathPart],
    ) -> Option<TypeDescriptor> {
        let mut current = descriptor.clone();
        for part in path {
            match (&current.shape, part) {
                (TypeShape::Aggregate(layout), AggregatePathPart::Member(name)) => {
                    let member = layout.members.iter().find(|member| member.name == *name)?;
                    current = member.descriptor.clone();
                }
                (
                    TypeShape::FixedArray {
                        dimensions,
                        element,
                    },
                    AggregatePathPart::Index(_),
                ) => {
                    if dimensions.len() <= 1 {
                        current = element.as_ref().clone();
                    } else {
                        current = TypeDescriptor {
                            two_state: current.two_state,
                            id: current.id,
                            name: current.name.clone(),
                            info: current.info.clone(),
                            shape: TypeShape::FixedArray {
                                dimensions: dimensions[1..].to_vec(),
                                element: element.clone(),
                            },
                        };
                    }
                }
                _ => return None,
            }
        }
        Some(current)
    }

    /// Compare two complete fixed unpacked aggregate values without
    /// flattening their storage into one packed expression.  Each leaf keeps
    /// its owned representation: packed leaves retain four-state comparison,
    /// real leaves use real comparison, and string leaves compare the owned
    /// runtime objects.  The aggregate result is the logical conjunction of
    /// leaf equalities; `!=`/case-`!=` invert that result after all leaves have
    /// participated, preserving unknown propagation for packed values.
    pub(super) fn lower_unpacked_aggregate_comparison(
        &mut self,
        path: &str,
        op: Operation,
        operands: &[NodeId],
    ) -> Result<Option<IrExpr>, String> {
        if !matches!(
            op,
            Operation::Equal | Operation::NotEqual | Operation::CaseEqual | Operation::CaseNotEqual
        ) {
            return Ok(None);
        }
        let [lhs, rhs] = operands else {
            return Ok(None);
        };
        if self.record_columns {
            let negate = matches!(op, Operation::NotEqual | Operation::CaseNotEqual);
            let case = matches!(op, Operation::CaseEqual | Operation::CaseNotEqual);
            match (
                self.column_record_storage(*lhs),
                self.column_record_storage(*rhs),
            ) {
                (Some(left), Some(right)) => {
                    let equality = self.record_equality(path, &left, &right, case)?;
                    return Ok(Some(if negate {
                        IrExpr::new(
                            IrExprKind::Un {
                                op: IrUnOp::LogNot,
                                a: Box::new(equality),
                            },
                            1,
                            false,
                            None,
                        )
                    } else {
                        equality
                    }));
                }
                (None, None)
                    if !self.column_record_type(*lhs) && !self.column_record_type(*rhs) => {}
                _ => return self.lower_record_call_comparison(path, *lhs, *rhs, case, negate),
            }
        }
        // Leaf-wise comparison needs storage on both sides. A parameter,
        // call or conditional operand is a fixed payload instead; the caller
        // then compares complete payloads bit for bit, which is the same
        // member-wise result for same-typed integral leaves (SV 11.4.5).
        // Real or string leaves have no payload and fail in that lowering.
        let (Some((left_target, left_aggregate)), Some((right_target, right_aggregate))) = (
            self.unpacked_aggregate_info(*lhs),
            self.unpacked_aggregate_info(*rhs),
        ) else {
            return Ok(None);
        };
        let compatible = match (
            left_aggregate.type_identity.as_deref(),
            right_aggregate.type_identity.as_deref(),
        ) {
            (Some(left), Some(right)) => left == right,
            (None, None) => left_target == right_target,
            _ => false,
        } && left_aggregate.kind == right_aggregate.kind
            && left_aggregate.members.len() == right_aggregate.members.len()
            && left_aggregate
                .members
                .iter()
                .zip(&right_aggregate.members)
                .all(|(left, right)| {
                    left.member.name == right.member.name
                        && left.member.descriptor == right.member.descriptor
                });
        if !compatible {
            return Err(format!(
                "aggregate equality compares incompatible types `{}` and `{}` in `{path}`",
                self.node(left_target).name,
                self.node(right_target).name
            ));
        }
        // A structure net is one packed payload with no member leaves. Against
        // variable storage, compare complete payloads instead: net members are
        // four-state integral, so this equals the member-wise result.
        let whole = |aggregate: &UnpackedAggregateInfo| matches!(aggregate.leaves.as_slice(), [leaf] if leaf.path.is_empty());
        if whole(&left_aggregate) != whole(&right_aggregate) {
            return Ok(None);
        }

        let compare = |op: IrBinOp, left: IrExpr, right: IrExpr| {
            if op == IrBinOp::CaseEq || op == IrBinOp::CaseNeq {
                if left.is_real() || right.is_real() {
                    return real_leaf_case_cmp_ir(op, left, right, path);
                }
                Ok(cmp_expr_ir(op, left, right))
            } else {
                common_cmp_expr_ir(op, left, right, path)
            }
        };
        let equality = if left_aggregate.kind == AggregateKind::UnpackedUnion {
            let left = left_aggregate.leaves.first().ok_or_else(|| {
                format!(
                    "unpacked union `{}` has no members",
                    self.node(left_target).name
                )
            })?;
            let right = right_aggregate.leaves.first().ok_or_else(|| {
                format!(
                    "unpacked union `{}` has no members",
                    self.node(right_target).name
                )
            })?;
            let left = left.signal.as_ref().ok_or_else(|| {
                format!(
                    "unpacked union `{}` has no packed storage",
                    self.node(left_target).name
                )
            })?;
            let right = right.signal.as_ref().ok_or_else(|| {
                format!(
                    "unpacked union `{}` has no packed storage",
                    self.node(right_target).name
                )
            })?;
            compare(
                if matches!(op, Operation::CaseEqual | Operation::CaseNotEqual) {
                    IrBinOp::CaseEq
                } else {
                    IrBinOp::Eq
                },
                self.signal_read_expr(left)?,
                self.signal_read_expr(right)?,
            )?
        } else {
            // A tagged union with native members compares its tags and
            // only the active member's leaves.
            let tagged = (left_aggregate.kind == AggregateKind::TaggedUnion)
                .then(|| self.query_descriptor(left_target))
                .flatten()
                .and_then(|descriptor| match &descriptor.shape {
                    TypeShape::Aggregate(layout) => Some(layout.clone()),
                    _ => None,
                });
            let mut tags = None;
            let mut equalities = Vec::with_capacity(left_aggregate.leaves.len());
            for left in &left_aggregate.leaves {
                let right = right_aggregate
                    .leaves
                    .iter()
                    .find(|right| right.path == left.path)
                    .ok_or_else(|| {
                        format!(
                            "aggregate equality path `{}` is missing in `{path}`",
                            aggregate_path_suffix(&left.path)
                        )
                    })?;
                if tagged.is_some() && is_native_tag_path(&left.path) {
                    tags = Some((
                        self.aggregate_leaf_read(left)?,
                        self.aggregate_leaf_read(right)?,
                    ));
                    continue;
                }
                let member_equal = match self.member_column_equality(op, left, right) {
                    Some(Some(equal)) => equal,
                    Some(None) => continue,
                    None => self.aggregate_leaf_equality(path, op, left, right)?,
                };
                equalities.push((left.path.clone(), member_equal));
            }
            match &tagged {
                Some(layout) => native_tagged_equality(
                    layout,
                    matches!(op, Operation::CaseEqual | Operation::CaseNotEqual),
                    equalities,
                    tags,
                )?,
                None => balanced_log_and(equalities.into_iter().map(|(_, equal)| equal).collect())
                    .ok_or_else(|| format!("aggregate equality has no value leaves in `{path}"))?,
            }
        };
        Ok(Some(
            if matches!(op, Operation::NotEqual | Operation::CaseNotEqual) {
                IrExpr::new(
                    IrExprKind::Un {
                        op: IrUnOp::LogNot,
                        a: Box::new(equality),
                    },
                    1,
                    false,
                    None,
                )
            } else {
                equality
            },
        ))
    }

    /// Equality of two whole member columns from one pair of their cell
    /// leaves: the comparison at the first cell, `Some(None)` at any other,
    /// and `None` when the leaves are not cells of member columns.
    fn member_column_equality(
        &self,
        op: Operation,
        left: &AggregateMemberInfo,
        right: &AggregateMemberInfo,
    ) -> Option<Option<IrExpr>> {
        let (left_column, right_column) = (member_cell_column(left)?, member_cell_column(right)?);
        let first = record_cell_indices(left)
            .iter()
            .zip(&left_column.dims)
            .all(|(index, (bound, _))| *index == i128::from(*bound));
        if !first {
            return Some(None);
        }
        let (left_array, right_array) = (
            self.reference_array(left_column.ir),
            self.reference_array(right_column.ir),
        );
        let case = matches!(op, Operation::CaseEqual | Operation::CaseNotEqual);
        let kind = if left_column.real {
            IrExprKind::FixedArrayCompare {
                left: left_array,
                right: right_array,
                case,
                negate: false,
            }
        } else {
            IrExprKind::FixedValueCompare {
                left: Box::new(IrFixedValue::Array(self.record_column_view(left_array))),
                right: Box::new(IrFixedValue::Array(self.record_column_view(right_array))),
                case,
                negate: false,
            }
        };
        Some(Some(IrExpr::new(kind, 1, false, None)))
    }

    /// Equality of one pair of corresponding record leaves.
    fn aggregate_leaf_equality(
        &mut self,
        path: &str,
        op: Operation,
        left: &AggregateMemberInfo,
        right: &AggregateMemberInfo,
    ) -> Result<IrExpr, String> {
        let compare = |op: IrBinOp, left: IrExpr, right: IrExpr| {
            if op == IrBinOp::CaseEq || op == IrBinOp::CaseNeq {
                if left.is_real() || right.is_real() {
                    return real_leaf_case_cmp_ir(op, left, right, path);
                }
                Ok(cmp_expr_ir(op, left, right))
            } else {
                common_cmp_expr_ir(op, left, right, path)
            }
        };
        Ok(match (left.object, right.object) {
            _ if left.container.is_some() || right.container.is_some() => {
                let (Some(left_container), Some(right_container)) =
                    (&left.container, &right.container)
                else {
                    return Err(format!(
                        "aggregate equality has mismatched container member `{}` in `{path}`",
                        aggregate_path_suffix(&left.path)
                    ));
                };
                // SV 7.2.2, 7.10: members compare element-wise.
                IrExpr::new(
                    IrExprKind::Container(Box::new(IrContainerExpr::Equal {
                        left: left_container.ir,
                        right: right_container.ir,
                        case: matches!(op, Operation::CaseEqual | Operation::CaseNotEqual),
                        negate: false,
                    })),
                    1,
                    false,
                    None,
                )
            }
            (Some(left), Some(right)) => {
                let left_index = self.reference_object(left);
                let right_index = self.reference_object(right);
                if matches!(
                    self.model.objects[left_index].ty,
                    IrObjectType::Chandle | IrObjectType::Semaphore
                ) {
                    if !matches!(
                        self.model.objects[right_index].ty,
                        IrObjectType::Chandle | IrObjectType::Semaphore
                    ) {
                        return Err(format!(
                            "aggregate equality has mismatched object members in `{path}`"
                        ));
                    }
                    object_query(
                        IrObjectQuery::ChandleEq(
                            IrChandleExpr::Read(left_index),
                            IrChandleExpr::Read(right_index),
                        ),
                        1,
                        false,
                    )
                } else {
                    let compare = IrExpr::new(
                        IrExprKind::ObjectQuery(Box::new(IrObjectQuery::StringCompare(
                            IrStringExpr::Read(left_index),
                            IrStringExpr::Read(right_index),
                            false,
                        ))),
                        32,
                        true,
                        None,
                    );
                    let zero = IrExpr::new(
                        IrExprKind::Const(
                            IrConst::packed(vec![0], vec![], vec![], 32, true, None)
                                .map_err(|error| error.to_string())?,
                        ),
                        32,
                        true,
                        None,
                    );
                    cmp_expr_ir(IrBinOp::Eq, compare, zero)
                }
            }
            (None, None) => compare(
                if matches!(op, Operation::CaseEqual | Operation::CaseNotEqual) {
                    IrBinOp::CaseEq
                } else {
                    IrBinOp::Eq
                },
                self.aggregate_leaf_read(left)?,
                self.aggregate_leaf_read(right)?,
            )?,
            _ => {
                return Err(format!(
                    "aggregate equality has mismatched object/scalar member `{}` in `{path}`",
                    aggregate_path_suffix(&left.path)
                ));
            }
        })
    }

    /// `==`/`!=`/`===`/`!==` where an operand is a nested record or member
    /// array of a record with string, real, handle or container leaves
    /// (a native record): member-wise like a whole record (SV 11.4.5).
    /// Fixed records keep their fixed-value comparison.
    pub(in super::super) fn lower_record_view_equality(
        &mut self,
        path: &str,
        op: Operation,
        operands: &[NodeId],
    ) -> Result<Option<IrExpr>, String> {
        if !matches!(
            op,
            Operation::Equal | Operation::NotEqual | Operation::CaseEqual | Operation::CaseNotEqual
        ) {
            return Ok(None);
        }
        let [lhs, rhs] = operands else {
            return Ok(None);
        };
        let (Some(left), Some(right)) = (self.record_view(*lhs), self.record_view(*rhs)) else {
            return Ok(None);
        };
        let native = |view: &copies::AggregateSelection| {
            self.query_descriptor(view.root)
                .is_some_and(|root| Self::fixed_descriptor_width_bits(root).is_none())
        };
        if (left.prefix.is_empty() && right.prefix.is_empty()) || !(native(&left) || native(&right))
        {
            return Ok(None);
        }
        self.lower_record_view_comparison(path, op, &left, &right)
            .map(Some)
    }

    /// The record storage an equality operand names: a whole record
    /// variable (empty prefix) or a nested record or member array selected
    /// by constant member and index steps. One leaf (a scalar, string or
    /// packed member) is not a view.
    fn record_view(&self, node: NodeId) -> Option<copies::AggregateSelection> {
        let selection = self.resolve_unpacked_aggregate(node)?;
        let leaves = &selection.storage.leaves;
        if selection.storage.columns
            || (!selection.prefix.is_empty()
                && (leaves.iter().any(|leaf| leaf.path == selection.prefix)
                    || !leaves
                        .iter()
                        .any(|leaf| leaf.path.starts_with(&selection.prefix))))
        {
            return None;
        }
        Some(selection)
    }

    /// Member-wise equality of two record views of equivalent types. Leaves
    /// pair by position, which is declaration and left-to-right index order,
    /// so member arrays with different bounds of equal extent compare
    /// element by element.
    fn lower_record_view_comparison(
        &mut self,
        path: &str,
        op: Operation,
        left: &copies::AggregateSelection,
        right: &copies::AggregateSelection,
    ) -> Result<IrExpr, String> {
        if left.descriptor != right.descriptor
            && !copies::equivalent_copy_shape(&left.descriptor, &right.descriptor)
        {
            return Err(format!(
                "aggregate equality compares incompatible types `{}` and `{}` in `{path}`",
                left.descriptor.name, right.descriptor.name
            ));
        }
        let leaves = |view: &copies::AggregateSelection| {
            view.storage
                .leaves
                .iter()
                .filter(|leaf| leaf.path.starts_with(&view.prefix))
                .cloned()
                .collect::<Vec<_>>()
        };
        let (left_leaves, right_leaves) = (leaves(left), leaves(right));
        if left_leaves.len() != right_leaves.len() || left_leaves.is_empty() {
            return Err(format!(
                "aggregate equality in `{path}` has mismatched record leaves"
            ));
        }
        let mut equality: Option<IrExpr> = None;
        for (left_leaf, right_leaf) in left_leaves.iter().zip(&right_leaves) {
            if left_leaf.path[left.prefix.len()..]
                .iter()
                .zip(&right_leaf.path[right.prefix.len()..])
                .any(|pair| {
                    matches!(
                        pair,
                        (AggregatePathPart::Member(a), AggregatePathPart::Member(b)) if a != b
                    )
                })
            {
                return Err(format!(
                    "aggregate equality in `{path}` pairs different members `{}` and `{}`",
                    aggregate_path_suffix(&left_leaf.path),
                    aggregate_path_suffix(&right_leaf.path)
                ));
            }
            // A selection of part of a member column compares by cell.
            let whole = |leaf: &AggregateMemberInfo, prefix: usize, column: &&ArrayInfo| {
                leaf.path.len() >= prefix + column.dims.len()
            };
            let member_equal = match (
                member_cell_column(left_leaf)
                    .filter(|column| whole(left_leaf, left.prefix.len(), column)),
                member_cell_column(right_leaf)
                    .filter(|column| whole(right_leaf, right.prefix.len(), column)),
            ) {
                (Some(_), Some(_)) => {
                    match self.member_column_equality(op, left_leaf, right_leaf) {
                        Some(Some(equal)) => equal,
                        Some(None) => continue,
                        None => self.aggregate_leaf_equality(path, op, left_leaf, right_leaf)?,
                    }
                }
                _ => self.aggregate_leaf_equality(path, op, left_leaf, right_leaf)?,
            };
            equality = Some(match equality {
                Some(previous) => cmp_expr_ir(IrBinOp::LogAnd, previous, member_equal),
                None => member_equal,
            });
        }
        let equality = equality.expect("nonempty leaves checked above");
        Ok(
            if matches!(op, Operation::NotEqual | Operation::CaseNotEqual) {
                IrExpr::new(
                    IrExprKind::Un {
                        op: IrUnOp::LogNot,
                        a: Box::new(equality),
                    },
                    1,
                    false,
                    None,
                )
            } else {
                equality
            },
        )
    }

    pub(in super::super) fn aggregate_leaf_lhs(
        &self,
        leaf: &AggregateMemberInfo,
    ) -> Result<IrLhs, String> {
        if let Some(cell) = leaf.array.as_ref().filter(|_| record_cell_leaf(leaf)) {
            return self.reference_lhs(IrLhs::ArrayElem {
                arr: self.reference_array(cell.ir),
                indices: record_cell_indices(leaf)
                    .into_iter()
                    .map(lhs_integer_expr)
                    .collect(),
                elem_sel: IrElemSel::Whole,
            });
        }
        let signal = leaf.signal.as_ref().ok_or_else(|| {
            format!(
                "aggregate member `{}` is not a packed or real assignment target",
                aggregate_path_suffix(&leaf.path)
            )
        })?;
        if signal.real {
            self.reference_lhs(IrLhs::Whole(signal.ir))
        } else {
            let width = leaf.member.ty.width.ok_or_else(|| {
                format!(
                    "aggregate member `{}` has unresolved width",
                    aggregate_path_suffix(&leaf.path)
                )
            })?;
            self.reference_lhs(IrLhs::Part(
                signal.ir,
                i64::from(width - 1),
                0,
                leaf.member.two_state,
            ))
        }
    }

    pub(in super::super) fn aggregate_leaf_read(
        &self,
        leaf: &AggregateMemberInfo,
    ) -> Result<IrExpr, String> {
        if let Some(cell) = leaf.array.as_ref().filter(|_| record_cell_leaf(leaf)) {
            return Ok(IrExpr::new(
                IrExprKind::ArrayRead {
                    arr: self.reference_array(cell.ir),
                    indices: record_cell_indices(leaf)
                        .into_iter()
                        .map(lhs_integer_expr)
                        .collect(),
                    elem_sel: IrElemSel::Whole,
                },
                cell.elem_width,
                cell.signed,
                None,
            ));
        }
        if let Some(image) = self.column_leaf_image(leaf) {
            return Ok(image);
        }
        let signal = leaf.signal.as_ref().ok_or_else(|| {
            format!(
                "aggregate member `{}` is not a packed or real expression",
                aggregate_path_suffix(&leaf.path)
            )
        })?;
        let value = self.signal_read_expr(signal)?;
        Ok(if signal.real {
            value
        } else {
            IrExpr::resize_to(
                value,
                leaf.member.ty.width.ok_or_else(|| {
                    format!(
                        "aggregate member `{}` has unresolved width",
                        aggregate_path_suffix(&leaf.path)
                    )
                })?,
                leaf.member.ty.signed,
            )
        })
    }

    pub(in super::super) fn aggregate_pattern_leaf_values(
        &self,
        path: &str,
        node: NodeId,
        layout: &crate::core::db::AggregateLayout,
        prefix: &[AggregatePathPart],
        out: &mut Vec<(Vec<AggregatePathPart>, NodeId)>,
    ) -> Result<(), String> {
        let values = self.aggregate_pattern_values(path, node, layout)?;
        for (index, value) in values {
            let member = layout.members.get(index).ok_or_else(|| {
                format!("aggregate pattern member index {index} is out of bounds in `{path}`")
            })?;
            let mut member_path = prefix.to_vec();
            member_path.push(AggregatePathPart::Member(member.name.clone()));
            self.aggregate_descriptor_pattern_values(
                path,
                value,
                &member.descriptor,
                &member_path,
                out,
            )?;
        }
        Ok(())
    }

    pub(in super::super) fn aggregate_descriptor_pattern_values(
        &self,
        path: &str,
        node: NodeId,
        descriptor: &TypeDescriptor,
        prefix: &[AggregatePathPart],
        out: &mut Vec<(Vec<AggregatePathPart>, NodeId)>,
    ) -> Result<(), String> {
        if self.pattern_stops.iter().any(|stop| stop == prefix) {
            out.push((prefix.to_vec(), node));
            return Ok(());
        }
        // Typed aggregate casts wrap the assignment-pattern operation in the
        // owned Slang graph.  The cast supplies the destination type; it does
        // not turn the nested pattern into a scalar default for every leaf.
        // Peel only casts whose eventual operand is an assignment pattern so
        // ordinary scalar casts remain value expressions.
        let pattern_node = self.unwrap_assignment_pattern_cast(node);
        let is_pattern = self
            .assignment_pattern_operands(path, pattern_node)?
            .is_some();
        if !is_pattern
            && matches!(
                descriptor.shape,
                TypeShape::Aggregate(_) | TypeShape::FixedArray { .. }
            )
            && self.query_descriptor(node).is_some_and(|source| {
                // An equivalent array item (SV 6.22.2: equal extents and
                // equivalent elements) is one whole value for its subarray,
                // left bound to left bound; only a scalar is a fill value.
                source.id == descriptor.id || copies::equivalent_copy_shape(source, descriptor)
            })
        {
            out.push((prefix.to_vec(), node));
            return Ok(());
        }
        match &descriptor.shape {
            TypeShape::Aggregate(layout)
                if matches!(
                    layout.kind,
                    AggregateKind::PackedStruct | AggregateKind::PackedUnion
                ) =>
            {
                out.push((prefix.to_vec(), node));
                Ok(())
            }
            TypeShape::Aggregate(layout) => {
                if is_pattern {
                    self.aggregate_pattern_leaf_values(path, pattern_node, layout, prefix, out)
                } else {
                    self.aggregate_descriptor_default_values(
                        path,
                        pattern_node,
                        descriptor,
                        prefix,
                        out,
                    )
                }
            }
            TypeShape::FixedArray {
                dimensions,
                element,
            } => {
                let (left, right) = dimensions.first().copied().ok_or_else(|| {
                    format!("fixed array pattern has no captured bounds in `{path}`")
                })?;
                let next = if dimensions.len() == 1 {
                    element.as_ref().clone()
                } else {
                    TypeDescriptor {
                        two_state: descriptor.two_state,
                        id: descriptor.id,
                        name: descriptor.name.clone(),
                        info: descriptor.info.clone(),
                        shape: TypeShape::FixedArray {
                            dimensions: dimensions[1..].to_vec(),
                            element: element.clone(),
                        },
                    }
                };
                if !is_pattern {
                    // A scalar default applied to an array member recurses
                    // through every element, so the full array descriptor
                    // (not the element) drives the fan-out.
                    return self.aggregate_descriptor_default_values(
                        path,
                        pattern_node,
                        descriptor,
                        prefix,
                        out,
                    );
                }
                let values =
                    self.fixed_pattern_operands(path, pattern_node, (left, right), &next)?;
                for (offset, value) in values.into_iter().enumerate() {
                    let index = if left >= right {
                        left - i32::try_from(offset).map_err(|_| {
                            format!("fixed array pattern index overflow in `{path}`")
                        })?
                    } else {
                        left + i32::try_from(offset).map_err(|_| {
                            format!("fixed array pattern index overflow in `{path}`")
                        })?
                    };
                    let mut element_path = prefix.to_vec();
                    element_path.push(AggregatePathPart::Index(index));
                    self.aggregate_descriptor_pattern_values(
                        path,
                        value,
                        &next,
                        &element_path,
                        out,
                    )?;
                }
                Ok(())
            }
            _ => {
                out.push((prefix.to_vec(), node));
                Ok(())
            }
        }
    }

    pub(in crate::sim::codegen::lowering) fn unwrap_assignment_pattern_cast(
        &self,
        node: NodeId,
    ) -> NodeId {
        let mut operand = node;
        while let NodeKind::Expr(ExprKind::Cast { operand: next, .. }) = self.kind(operand) {
            operand = *next;
        }
        if matches!(
            self.kind(operand),
            NodeKind::Expr(ExprKind::Operation {
                op: Operation::AssignmentPattern | Operation::MultiAssignmentPattern,
                ..
            })
        ) {
            operand
        } else {
            node
        }
    }

    /// Expand a scalar/default value through every recursive leaf while
    /// retaining the original source node for single-evaluation lowering.
    fn aggregate_descriptor_default_values(
        &self,
        path: &str,
        node: NodeId,
        descriptor: &TypeDescriptor,
        prefix: &[AggregatePathPart],
        out: &mut Vec<(Vec<AggregatePathPart>, NodeId)>,
    ) -> Result<(), String> {
        match &descriptor.shape {
            TypeShape::Aggregate(layout) => {
                if matches!(
                    layout.kind,
                    AggregateKind::PackedUnion | AggregateKind::UnpackedUnion
                ) {
                    return Err(format!(
                        "untagged union assignment pattern in `{path}` must select exactly one member"
                    ));
                }
                for member in &layout.members {
                    let mut member_path = prefix.to_vec();
                    member_path.push(AggregatePathPart::Member(member.name.clone()));
                    self.aggregate_descriptor_default_values(
                        path,
                        node,
                        &member.descriptor,
                        &member_path,
                        out,
                    )?;
                }
                Ok(())
            }
            TypeShape::FixedArray {
                dimensions,
                element,
            } => {
                let (left, right) = dimensions.first().copied().ok_or_else(|| {
                    format!("fixed array pattern has no captured bounds in `{path}`")
                })?;
                let next = if dimensions.len() == 1 {
                    element.as_ref().clone()
                } else {
                    TypeDescriptor {
                        two_state: descriptor.two_state,
                        id: descriptor.id,
                        name: descriptor.name.clone(),
                        info: descriptor.info.clone(),
                        shape: TypeShape::FixedArray {
                            dimensions: dimensions[1..].to_vec(),
                            element: element.clone(),
                        },
                    }
                };
                let count = (i64::from(left) - i64::from(right)).unsigned_abs() + 1;
                let count = usize::try_from(count)
                    .map_err(|_| format!("fixed array pattern is too large in `{path}`"))?;
                for offset in 0..count {
                    let offset = i32::try_from(offset)
                        .map_err(|_| format!("fixed array pattern index overflow in `{path}`"))?;
                    let index = if left >= right {
                        left - offset
                    } else {
                        left + offset
                    };
                    let mut element_path = prefix.to_vec();
                    element_path.push(AggregatePathPart::Index(index));
                    self.aggregate_descriptor_default_values(
                        path,
                        node,
                        &next,
                        &element_path,
                        out,
                    )?;
                }
                Ok(())
            }
            _ => {
                out.push((prefix.to_vec(), node));
                Ok(())
            }
        }
    }

    fn fixed_pattern_operands(
        &self,
        path: &str,
        node: NodeId,
        bounds: (i32, i32),
        element: &TypeDescriptor,
    ) -> Result<Vec<NodeId>, String> {
        let (left, right) = bounds;
        let count = (i64::from(left) - i64::from(right)).unsigned_abs() + 1;
        let count = usize::try_from(count)
            .map_err(|_| format!("fixed array pattern is too large in `{path}`"))?;
        let Some(values) = self.assignment_pattern_operands(path, node)? else {
            return Err(format!(
                "array initializer in `{path}` is not an assignment pattern"
            ));
        };
        let tagged = values.iter().any(|value| {
            matches!(
                self.kind(*value),
                NodeKind::Expr(ExprKind::TaggedPattern { .. })
            )
        });
        if !tagged {
            if values.len() != count {
                return Err(format!(
                    "array assignment pattern in `{path}` has {} positional values; expected {count}",
                    values.len()
                ));
            }
            return Ok(values);
        }
        if values.iter().any(|value| {
            !matches!(
                self.kind(*value),
                NodeKind::Expr(ExprKind::TaggedPattern { .. })
            )
        }) {
            return Err(format!(
                "mixed positional and keyed array assignment pattern in `{path}` is not supported"
            ));
        }

        let mut explicit = vec![None; count];
        let mut type_values = Vec::<(crate::core::db::AssignmentPatternKeyType, NodeId)>::new();
        let mut default = None;
        for operand in values {
            let NodeKind::Expr(ExprKind::TaggedPattern {
                key,
                key_type,
                value,
                ..
            }) = self.kind(operand)
            else {
                continue;
            };
            let key = key.as_deref().ok_or_else(|| {
                format!("array assignment pattern key is unavailable in `{path}`")
            })?;
            let value = value.ok_or_else(|| {
                format!("array assignment pattern key `{key}` has no value in `{path}`")
            })?;
            if key == "default" {
                if default.replace(value).is_some() {
                    return Err(format!(
                        "duplicate default key in array assignment pattern in `{path}`"
                    ));
                }
                continue;
            }
            if let Some(index) = self.assignment_pattern_index_key(path, operand)? {
                let index = i32::try_from(index).map_err(|_| {
                    format!("array assignment pattern index `{key}` is out of range in `{path}")
                })?;
                let offset = if left >= right {
                    i64::from(left) - i64::from(index)
                } else {
                    i64::from(index) - i64::from(left)
                };
                let Some(offset) = usize::try_from(offset)
                    .ok()
                    .filter(|offset| *offset < count)
                else {
                    return Err(format!(
                        "array assignment pattern index `{key}` is out of bounds in `{path}`"
                    ));
                };
                if explicit[offset].replace(value).is_some() {
                    return Err(format!(
                        "duplicate array assignment pattern index `{key}` in `{path}`"
                    ));
                }
                continue;
            }
            let Some(key_type) = key_type else {
                return Err(format!(
                    "array assignment pattern key `{key}` has no matching index or type in `{path}`"
                ));
            };
            type_values.push(((**key_type).clone(), value));
        }

        let mut resolved = Vec::with_capacity(count);
        for (offset, explicit_value) in explicit.iter().copied().enumerate().take(count) {
            let value = explicit_value
                .or_else(|| {
                    type_values.iter().rev().find_map(|(key_type, value)| {
                        super::super::collection::pattern_key_matches_descriptor(
                            key_type,
                            element,
                            Self::descriptor_two_state(element),
                            None,
                        )
                        .then_some(*value)
                    })
                })
                .or(default);
            let Some(value) = value else {
                let offset = i32::try_from(offset).unwrap_or(i32::MAX);
                let index = if left >= right {
                    left - offset
                } else {
                    left + offset
                };
                return Err(format!(
                    "array assignment pattern in `{path}` does not cover index `{index}`"
                ));
            };
            resolved.push(value);
        }
        Ok(resolved)
    }

    fn descriptor_two_state(descriptor: &TypeDescriptor) -> bool {
        matches!(
            descriptor.info.kind.as_str(),
            "bit" | "byte" | "shortint" | "int" | "longint" | "time"
        )
    }

    /// Convert a pre-IR [`Lhs`] to its [`IrLhs`] form using the registered
    /// model indices.
    pub(in super::super) fn lhs_to_ir(&self, lh: Lhs) -> Result<IrLhs, String> {
        Ok(match lh {
            Lhs::Whole(info) => self.reference_lhs(IrLhs::Whole(info.ir))?,
            Lhs::WholeRef {
                addr,
                width,
                signed,
                two_state,
                shortreal,
            } => IrLhs::WholeRef {
                addr,
                width,
                signed,
                two_state,
                shortreal,
            },
            Lhs::Ref {
                addr,
                width,
                signed,
                two_state,
                const_ref,
            } => IrLhs::Ref {
                addr,
                width,
                signed,
                two_state,
                const_ref,
                bit: None,
            },
            Lhs::Canonical(lhs) => self.reference_lhs(lhs)?,
            Lhs::Bit(info, index, two_state) => {
                self.reference_lhs(IrLhs::Bit(info.ir, Box::new(index), two_state))?
            }
            Lhs::Part(info, left, right, two_state) => {
                let (left, right, _) =
                    checked_select_bounds(left, right, "assignment part select")?;
                self.reference_lhs(IrLhs::Part(info.ir, left, right, two_state))?
            }
            Lhs::IdxPart(info, base, width_expr, width, neg, two_state) => {
                self.reference_lhs(IrLhs::IdxPart(
                    info.ir,
                    Box::new(base),
                    Box::new(width_expr),
                    width,
                    neg,
                    two_state,
                ))?
            }
            Lhs::ArrayElem(ae) => self.reference_lhs(IrLhs::ArrayElem {
                arr: self.reference_array(ae.arr.ir),
                indices: ae.indices,
                elem_sel: match ae.elem_sel {
                    ElemSel::Whole => IrElemSel::Whole,
                    ElemSel::Part(l, r) => {
                        let (left, right, _) =
                            checked_select_bounds(l, r, "array-element assignment part select")?;
                        IrElemSel::Part(left, right)
                    }
                    ElemSel::Bit(index) => IrElemSel::Bit(Box::new(index)),
                    ElemSel::Indexed(base, width, negative) => IrElemSel::Indexed {
                        base: Box::new(base),
                        width,
                        negative,
                    },
                },
            })?,
            Lhs::Stream {
                parts,
                slice,
                direction,
            } => {
                let mut ir_parts = Vec::with_capacity(parts.len());
                let mut width = 0u32;
                for part in parts {
                    let part = self.lhs_to_ir(part)?;
                    let part_width = packed_lhs_width(&self.model, &part).ok_or_else(|| {
                        "streaming assignment target has no packed width".to_string()
                    })?;
                    width = width.checked_add(part_width).ok_or_else(|| {
                        "streaming assignment target width exceeds the supported range".to_string()
                    })?;
                    if width > LLG_MAX_WIDTH {
                        return Err(format!(
                            "streaming assignment target is {width} bits wide; the runtime \
                             maximum supported width is {LLG_MAX_WIDTH}"
                        ));
                    }
                    ir_parts.push((part, part_width));
                }
                if width == 0 {
                    return Err("empty streaming assignment target".to_string());
                }
                let slice = slice
                    .unwrap_or(1)
                    .min(u128::from(width))
                    .try_into()
                    .expect("packed stream width fits u32");
                IrLhs::Stream {
                    parts: ir_parts,
                    width,
                    slice,
                    direction,
                }
            }
        })
    }
}
