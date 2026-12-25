//! Conditional operators whose result is a native record (SV 11.4.11).
//!
//! A known predicate assigns exactly one arm. An ambiguous predicate
//! evaluates both arms once and merges a record leaf by leaf: a leaf
//! (including each element of a fixed array member) that matches keeps that
//! value, and any other leaf takes its default-uninitialized value. A
//! queue, dynamic or associative member merges element by element, as a
//! whole container operand does (decision R05-D2). A tagged union merges
//! its tag and each member as a whole.

use super::super::super::expressions::ExpandedConditional;
use super::*;

/// The conditional assignment of a native record.
struct NativeConditional<'t> {
    target: &'t NativeEndpoint,
    descriptor: &'t TypeDescriptor,
    nba: bool,
}

impl ExpandedConditional for NativeConditional<'_> {
    type Operand = NativeEndpoint;

    fn nested(
        &mut self,
        cg: &mut Codegen<'_>,
        path: &str,
        arm: NodeId,
    ) -> Result<Option<NodeId>, String> {
        let source = cg.p30_unwrap_cast(arm);
        if !cg.native_record_conditional(source) {
            return Ok(None);
        }
        // Elements an alternative stages are bound around all of it.
        if cg.stage_expression_members(path, arm)?.is_some() {
            cg.discard_element_member_staging();
            return Ok(None);
        }
        Ok(Some(source))
    }

    fn assign(
        &mut self,
        cg: &mut Codegen<'_>,
        path: &str,
        dst: Option<&NativeEndpoint>,
        arm: NodeId,
    ) -> Result<IrStmt, String> {
        let (target, nba) = dst.map_or((self.target, self.nba), |dst| (dst, false));
        cg.native_arm_into(path, target, self.descriptor, arm, nba)
    }

    /// Record variables are read in place; any other arm (call, pattern,
    /// nested conditional) is first assigned to a lexical temporary of the
    /// record type.
    fn evaluate(
        &mut self,
        cg: &mut Codegen<'_>,
        path: &str,
        arm: NodeId,
        out: &mut Vec<IrStmt>,
    ) -> Result<NativeEndpoint, String> {
        if let Some((endpoint, _)) = cg.native_endpoint(cg.p30_unwrap_cast(arm))? {
            return Ok(endpoint);
        }
        let endpoint = self.declare_kept(cg, arm, out)?;
        let layout = cg
            .native_layout(arm)?
            .ok_or("native conditional arm has no record layout")?;
        out.push(cg.native_arm_into(path, &endpoint, &layout.descriptor, arm, false)?);
        Ok(endpoint)
    }

    fn reads_in_place(&mut self, cg: &mut Codegen<'_>, arm: NodeId) -> Result<bool, String> {
        Ok(cg.native_endpoint(cg.p30_unwrap_cast(arm))?.is_some())
    }

    fn declare_kept(
        &mut self,
        cg: &mut Codegen<'_>,
        node: NodeId,
        out: &mut Vec<IrStmt>,
    ) -> Result<NativeEndpoint, String> {
        let value = cg.native_temporary(node)?;
        out.push(IrStmt::NativeValueDeclare(value));
        Ok(NativeEndpoint::Value {
            value,
            prefix: Vec::new(),
        })
    }

    fn merge(
        &mut self,
        cg: &mut Codegen<'_>,
        path: &str,
        dst: Option<&NativeEndpoint>,
        left: &NativeEndpoint,
        right: &NativeEndpoint,
    ) -> Result<Vec<IrStmt>, String> {
        let (target, nba) = dst.map_or((self.target, self.nba), |dst| (dst, false));
        cg.native_conditional_merge(path, target, self.descriptor, left, right, nba)
    }

    fn private_target(&self, cg: &Codegen<'_>) -> Option<NativeEndpoint> {
        let NativeEndpoint::Value { value, .. } = self.target else {
            return None;
        };
        (!self.nba && cg.native_temporaries.contains(value)).then(|| self.target.clone())
    }

    fn copy(
        &mut self,
        cg: &mut Codegen<'_>,
        path: &str,
        dst: Option<&NativeEndpoint>,
        src: &NativeEndpoint,
    ) -> Result<IrStmt, String> {
        let (target, nba) = dst.map_or((self.target, self.nba), |dst| (dst, false));
        cg.native_transfer(path, target, src, nba)
    }
}

impl Codegen<'_> {
    /// Whether `node` is a conditional operator producing a native record.
    pub(in crate::sim::codegen) fn native_record_conditional(&self, node: NodeId) -> bool {
        self.is_conditional(node) && self.native_value_type(node).is_some()
    }

    /// Assign the conditional `source` to `target`.
    pub(super) fn native_conditional_into(
        &mut self,
        path: &str,
        target: &NativeEndpoint,
        descriptor: &TypeDescriptor,
        source: NodeId,
        nba: bool,
    ) -> Result<IrStmt, String> {
        let mut sink = NativeConditional {
            target,
            descriptor,
            nba,
        };
        self.expand_conditional(path, &mut sink, source)
    }

    /// Assign one arm. An arm that runs only when taken stages the nested
    /// elements it reads itself: the statement could not stage them, since a
    /// skipped arm must not locate a missing entry.
    fn native_arm_into(
        &mut self,
        path: &str,
        target: &NativeEndpoint,
        descriptor: &TypeDescriptor,
        arm: NodeId,
        nba: bool,
    ) -> Result<IrStmt, String> {
        let staged = self.stage_expression_members(path, arm)?;
        let assign = self.native_assign_into(path, target, descriptor, arm, nba);
        let Some((before, after)) = staged else {
            return assign;
        };
        self.end_element_member_staging();
        let mut statements = before;
        statements.push(assign?);
        statements.extend(after);
        Ok(IrStmt::Block(statements))
    }

    /// Merge two evaluated arms into `target`, which may be one of them.
    fn native_conditional_merge(
        &mut self,
        path: &str,
        target: &NativeEndpoint,
        descriptor: &TypeDescriptor,
        left: &NativeEndpoint,
        right: &NativeEndpoint,
        nba: bool,
    ) -> Result<Vec<IrStmt>, String> {
        let mut statements = Vec::new();
        let mut targets = self.endpoint_leaves(target)?;
        let mut lefts = self.endpoint_leaves(left)?;
        let mut rights = self.endpoint_leaves(right)?;
        if targets.is_empty()
            || targets.len() != lefts.len()
            || targets.len() != rights.len()
            || targets
                .iter()
                .zip(&lefts)
                .zip(&rights)
                .any(|(((target, _), (left, _)), (right, _))| target != left || target != right)
        {
            return Err(format!(
                "native record conditional in `{path}` has incompatible leaf layouts"
            ));
        }
        let tagged = matches!(
            &descriptor.shape,
            TypeShape::Aggregate(layout) if layout.kind == AggregateKind::TaggedUnion
        );
        // A fixed member array in a slot, and a container member of a
        // record, merge by element, in temporaries.
        let mut slots = Vec::new();
        let mut position = 0;
        while position < targets.len() {
            let trio = [
                &targets[position].1,
                &lefts[position].1,
                &rights[position].1,
            ];
            let fixed = trio.iter().find_map(|leaf| match leaf {
                NativeEndpointLeaf::Slot(_, fixed) => Some((**fixed).clone()),
                _ => None,
            });
            let containers = trio.map(|leaf| match leaf {
                NativeEndpointLeaf::Container(container) => Some(*container),
                _ => None,
            });
            let operands = match (fixed, containers) {
                (Some(fixed), _) => {
                    let left = self.slot_merge_arm(&fixed, &lefts[position].1, &mut statements)?;
                    let right =
                        self.slot_merge_arm(&fixed, &rights[position].1, &mut statements)?;
                    Some((left, right, self.fixed_leaf_temporary(&fixed)))
                }
                (None, [Some(target), Some(left), Some(right)]) if !tagged => {
                    Some((left, right, self.container_temporary_like(target)))
                }
                _ => None,
            };
            let Some((left, right, merged)) = operands else {
                position += 1;
                continue;
            };
            statements.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(
                merged,
            ))));
            statements.push(IrStmt::Container(Box::new(IrContainerStmt::Merge {
                dst: merged,
                left,
                right,
            })));
            slots.push((targets.remove(position).1, merged));
            lefts.remove(position);
            rights.remove(position);
        }
        let sequence = self.native_copy_sequence;
        self.native_copy_sequence += 1;
        // Capture both arms completely before any write: the target may be
        // one of the arms.
        let mut captured = Vec::with_capacity(lefts.len() * 2);
        for (side, leaves) in [("a", &lefts), ("b", &rights)] {
            for (position, (_, leaf)) in leaves.iter().enumerate() {
                let value = self.endpoint_leaf_read(leaf)?;
                let name = format!("_llg_native_merge_{sequence}_{side}{position}");
                captured.push(capture_leaf(value, name, &mut statements));
            }
        }
        let (left_values, right_values) = captured.split_at(lefts.len());
        // Leaves that merge together: one leaf of a record (SV 11.4.11), or
        // the leaves of one immediate member of a tagged union. Container
        // members follow the scalar leaves, so a union member's leaves need
        // not be adjacent.
        let mut members: Vec<(Vec<AggregatePathPart>, Vec<usize>)> = Vec::new();
        for (position, (leaf_path, _)) in targets.iter().enumerate() {
            let member = if tagged {
                leaf_path.iter().take(1).cloned().collect()
            } else {
                leaf_path.clone()
            };
            match members.iter_mut().find(|(existing, _)| *existing == member) {
                Some((_, positions)) => positions.push(position),
                None => members.push((member, vec![position])),
            }
        }
        for (_, positions) in members {
            let mut matched: Option<IrExpr> = None;
            let mut keep = Vec::with_capacity(positions.len());
            let mut reset = Vec::with_capacity(positions.len());
            for position in positions {
                let (leaf_path, leaf) = &targets[position];
                let (left, right) = (&left_values[position], &right_values[position]);
                let equal = self.known_member_match(path, left.clone(), right.clone())?;
                matched = Some(match matched {
                    Some(previous) => cmp_expr_ir(IrBinOp::LogAnd, previous, equal),
                    None => equal,
                });
                keep.push(self.endpoint_leaf_write(path, leaf, left.clone(), nba)?);
                match leaf {
                    // A container in an unmatched tagged-union member is
                    // empty (SV Table 6-7).
                    NativeEndpointLeaf::Container(container) => {
                        reset.extend(self.container_cleared(*container));
                    }
                    _ => {
                        let default = self.native_leaf_default(path, descriptor, leaf_path)?;
                        reset.push(self.endpoint_leaf_write(path, leaf, default, nba)?);
                    }
                }
            }
            statements.push(IrStmt::If {
                cond: matched.ok_or("native record member has no leaves")?,
                then_: keep,
                els: Some(reset),
                check: IrUniquePriorityCheck::None,
            });
        }
        for (leaf, merged) in slots {
            statements.push(self.endpoint_leaf_write(
                path,
                &leaf,
                LeafValue::Container(merged),
                nba,
            )?);
        }
        Ok(statements)
    }

    /// The elements of one arm's fixed member array as a container: a slot
    /// is copied out, as a merge reads containers.
    fn slot_merge_arm(
        &mut self,
        fixed: &NativeFixedLeaf,
        arm: &NativeEndpointLeaf,
        statements: &mut Vec<IrStmt>,
    ) -> Result<usize, String> {
        match arm {
            NativeEndpointLeaf::Container(container) => Ok(*container),
            NativeEndpointLeaf::Slot(value, leaf) => {
                let temporary = self.fixed_leaf_temporary(fixed);
                statements.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(
                    temporary,
                ))));
                statements.push(IrStmt::Container(Box::new(
                    IrContainerStmt::ValueItemToContainer {
                        root: IrValueItemRoot::Value(*value),
                        items: leaf.items.clone(),
                        container: temporary,
                    },
                )));
                Ok(temporary)
            }
            _ => Err("native record conditional pairs a member array with a scalar".to_owned()),
        }
    }

    /// A known test that two captured leaves match; container members
    /// match when their elements do (SV 7.2.2, 7.10).
    fn known_member_match(
        &self,
        path: &str,
        left: LeafValue,
        right: LeafValue,
    ) -> Result<IrExpr, String> {
        let (LeafValue::Container(left), LeafValue::Container(right)) = (&left, &right) else {
            return known_leaf_match(path, left, right);
        };
        Ok(IrExpr::new(
            IrExprKind::Container(Box::new(IrContainerExpr::Equal {
                left: *left,
                right: *right,
                case: true,
                negate: false,
            })),
            1,
            false,
            None,
        ))
    }

    /// The default-uninitialized value of the leaf at `leaf_path` below a
    /// record of type `descriptor` (SV Table 6-7).
    fn native_leaf_default(
        &self,
        path: &str,
        descriptor: &TypeDescriptor,
        leaf_path: &[AggregatePathPart],
    ) -> Result<LeafValue, String> {
        // A tagged union's tag defaults to X: no member is active.
        if let (TypeShape::Aggregate(layout), [AggregatePathPart::Member(name)]) =
            (&descriptor.shape, leaf_path)
        {
            if name == NATIVE_TAG_MEMBER {
                let width = layout
                    .tag_bits()
                    .ok_or_else(|| format!("tagged union in `{path}` has no tag"))?;
                return Ok(LeafValue::Packed(IrExpr::new(
                    IrExprKind::Const(IrConst::integral_default(width, false)),
                    width,
                    false,
                    None,
                )));
            }
        }
        let leaf = Self::descriptor_at_path(descriptor, leaf_path)
            .ok_or_else(|| format!("native record leaf in `{path}` has no type"))?;
        Ok(match &leaf.shape {
            TypeShape::String => LeafValue::String(IrStringExpr::Literal(Vec::new())),
            TypeShape::Opaque { .. } => LeafValue::Chandle(IrChandleExpr::Null),
            TypeShape::Real { .. } => LeafValue::Real(real_literal_expr(0.0)),
            _ => {
                let constant = Self::fixed_descriptor_uninitialized(&leaf).ok_or_else(|| {
                    format!("native record leaf in `{path}` has no default-uninitialized value")
                })?;
                let (width, signed) = (constant.width, constant.signed);
                LeafValue::Packed(IrExpr::new(
                    IrExprKind::Const(constant),
                    width,
                    signed,
                    None,
                ))
            }
        })
    }
}

/// A known (0/1) test that two captured leaves match. Packed leaves match
/// only when equality is known true, so X/Z never matches (as for fixed
/// aggregates); strings compare bytes and chandles compare pointers.
fn known_leaf_match(path: &str, left: LeafValue, right: LeafValue) -> Result<IrExpr, String> {
    Ok(match (left, right) {
        (LeafValue::String(a), LeafValue::String(b)) => cmp_expr_ir(
            IrBinOp::Eq,
            IrExpr::new(
                IrExprKind::ObjectQuery(Box::new(IrObjectQuery::StringCompare(a, b, false))),
                32,
                true,
                None,
            ),
            const_bits_expr(32, false),
        ),
        (LeafValue::Chandle(a), LeafValue::Chandle(b)) => IrExpr::new(
            IrExprKind::ObjectQuery(Box::new(IrObjectQuery::ChandleEq(a, b))),
            1,
            false,
            None,
        ),
        (LeafValue::Real(a), LeafValue::Real(b)) => common_cmp_expr_ir(IrBinOp::Eq, a, b, path)?,
        (LeafValue::Packed(a), LeafValue::Packed(b)) => cmp_expr_ir(
            IrBinOp::CaseEq,
            common_cmp_expr_ir(IrBinOp::Eq, a, b, path)?,
            const_bits_expr(1, true),
        ),
        _ => {
            return Err(format!(
                "native record conditional in `{path}` has mismatched member kinds"
            ))
        }
    })
}
