//! Container members of member-array cells selected at run time
//! (`s.e[i].q`, `mr.e[i].q`, `h.m.e[i].q`) below
//! [`crate::sim::ir::LLG_RECORD_COLUMN_MIN_CELLS`] cells. Each cell's member
//! is an array of its own, so a statement that evaluates its operands once
//! lowers once per cell under a decision tree over the index taken when the
//! statement starts (S07-D16), and once more for an index that selects no
//! cell: that branch reads an empty array and its writes go nowhere (SV
//! 7.4.6). The branches a statement's selections multiply to are bounded by
//! the record selection limit.

use super::super::collection::member_select_statement;
use super::*;

/// The branches one statement's cell selections may multiply to.
const MEMBER_CELL_BRANCH_LIMIT: usize = 256;

/// The lowered branch of each declared cell, and the one for no cell.
type CellBranches = (Vec<(i32, Option<IrStmt>)>, IrStmt);

/// A run-time cell select whose container member a statement names.
pub(super) struct MemberCell {
    /// The container member (`s.e[i].q`).
    member: NodeId,
    /// The index of the cell select.
    index: NodeId,
    /// The declared bounds of the member array.
    bounds: (i32, i32),
    /// A constant index outside the bounds: only the branch that selects no
    /// cell is lowered.
    unselected: bool,
}

impl EmitCtx<'_, '_> {
    /// The first container member below a cell selected at run time that
    /// statement `h` names, when `h` evaluates its operands once, at its
    /// start: an assignment without timing control, a call, a system task or
    /// a `return`. Conditions, loop headers and waits keep their rejection.
    pub(super) fn statement_member_cell(&mut self, h: NodeId) -> Option<MemberCell> {
        if !matches!(
            self.cg.kind(h),
            NodeKind::Stmt(StmtKind::Assign { delay: None, .. })
                | NodeKind::Stmt(StmtKind::Return { .. })
                | NodeKind::SysCall { .. }
                | NodeKind::FuncCall { .. }
                | NodeKind::MethodCall { .. }
        ) {
            return None;
        }
        let mut pending = vec![h];
        while let Some(node) = pending.pop() {
            if node != h && matches!(self.cg.kind(node), NodeKind::Stmt(_)) {
                continue;
            }
            if let Some(cell) = self.member_cell(node) {
                if self.member_cell_resolves(&cell) {
                    return Some(cell);
                }
            }
            pending.extend(self.cg.node(node).children.iter().rev().copied());
        }
        None
    }

    /// A container member of a cell selected at run time in a condition,
    /// loop header, wait or timed assignment of statement `h`, which
    /// evaluates it again or after the statement starts: it rejects at the
    /// member. Nested statements check their own expressions.
    pub(super) fn reject_member_cells(&mut self, h: NodeId) -> Result<(), String> {
        let mut pending = match self.cg.kind(h) {
            NodeKind::Stmt(
                StmtKind::While { cond, .. }
                | StmtKind::DoWhile { cond, .. }
                | StmtKind::Repeat { cond, .. }
                | StmtKind::Wait { cond }
                | StmtKind::For { cond, .. },
            ) => vec![*cond],
            NodeKind::Stmt(StmtKind::Foreach {
                array: Some(array), ..
            }) => vec![*array],
            NodeKind::Stmt(StmtKind::IfElse { predicate, .. }) => predicate
                .clauses
                .iter()
                .map(|clause| clause.expression)
                .collect(),
            NodeKind::Stmt(StmtKind::Assign { delay: Some(_), .. }) => {
                self.cg.node(h).children.clone()
            }
            _ => return Ok(()),
        };
        while let Some(node) = pending.pop() {
            if matches!(self.cg.kind(node), NodeKind::Stmt(_)) {
                continue;
            }
            if let Some(cell) = self
                .member_cell(node)
                .filter(|cell| self.member_cell_resolves(cell))
            {
                return Err(self.cg.locate_error(
                    cell.member,
                    format!(
                        "a queue, dynamic or associative member of a member-array cell selected at run time in `{}` is supported in assignments without timing control, calls, system tasks and `return` statements, not in a condition, loop header, wait or timed assignment; copy it to a variable first",
                        self.path
                    ),
                ));
            }
            pending.extend(self.cg.node(node).children.iter().copied());
        }
        Ok(())
    }

    /// `node` as a queue, dynamic or associative member of a cell of a
    /// one-dimensional record member array below 16 cells selected by a
    /// run-time index, or by a constant one outside the array. A record
    /// element of an array stages its members instead
    /// (`stage_element_members`).
    fn member_cell(&self, node: NodeId) -> Option<MemberCell> {
        if !matches!(
            self.cg.kind(node),
            NodeKind::Expr(ExprKind::HierPath { .. } | ExprKind::MemberSelect { .. })
        ) || !matches!(
            self.cg
                .query_descriptor(node)
                .map(|descriptor| &descriptor.shape),
            Some(TypeShape::Container { .. })
        ) || self.cg.names_element_member(node)
            || self.cg.element_container_target(node).is_some()
        {
            return None;
        }
        let select = self.cg.node(node).children.first().copied()?;
        let NodeKind::Expr(ExprKind::ArraySelect { base, indices }) = self.cg.kind(select) else {
            return None;
        };
        if self.cg.names_element_member(select) {
            return None;
        }
        let [index] = indices[..] else {
            return None;
        };
        let constant = self.cg.eval_bound_i128(index).ok();
        let Some(TypeShape::FixedArray {
            dimensions,
            element,
        }) = self
            .cg
            .query_descriptor(*base)
            .map(|descriptor| descriptor.shape.clone())
        else {
            return None;
        };
        let [(left, right)] = dimensions[..] else {
            return None;
        };
        let cells = left.abs_diff(right) as usize + 1;
        let declared = i128::from(left.min(right))..=i128::from(left.max(right));
        if constant.is_some_and(|value| declared.contains(&value)) {
            return None;
        }
        (matches!(element.shape, TypeShape::Aggregate(_))
            && (cells as u64) < crate::sim::ir::LLG_RECORD_COLUMN_MIN_CELLS)
            .then_some(MemberCell {
                member: node,
                index,
                bounds: (left, right),
                unselected: constant.is_some(),
            })
    }

    /// Whether the member `cell` names is an array once its index is a
    /// declared one, as with a constant index: only such members lower per
    /// cell.
    fn member_cell_resolves(&mut self, cell: &MemberCell) -> bool {
        let (left, right) = cell.bounds;
        let previous = self
            .cg
            .index_pins
            .insert(cell.index, i128::from(left.min(right)));
        let resolves = self.cg.container_of(cell.member).is_some();
        match previous {
            Some(value) => self.cg.index_pins.insert(cell.index, value),
            None => self.cg.index_pins.remove(&cell.index),
        };
        resolves
    }

    /// Lower statement `h` once per cell of `cell`'s member array, and once
    /// for an index selecting none, under a decision tree over the index.
    pub(super) fn lower_per_member_cell(
        &mut self,
        h: NodeId,
        cell: MemberCell,
    ) -> Result<IrStmt, String> {
        let (left, right) = cell.bounds;
        let (low, high) = (left.min(right), left.max(right));
        if cell.unselected {
            return self.lower_unselected_cell(h, &cell, low);
        }
        let cells = low.abs_diff(high) as usize + 1;
        let span = self.cg.record_ref_pin_span;
        let branches_total = span.saturating_mul(cells + 1);
        if branches_total > MEMBER_CELL_BRANCH_LIMIT {
            return Err(format!(
                "run-time selections of member-array cells holding queue, dynamic or associative members in `{}` multiply to {branches_total} branches; at most {MEMBER_CELL_BRANCH_LIMIT} are supported",
                self.path
            ));
        }
        let mut statements = Vec::new();
        let hoist = !self.cg.side_effect_free(cell.index);
        let path = self.path.clone();
        let (index, width) =
            self.cg
                .member_select_index(&path, cell.index, hoist, &mut statements)?;
        self.cg.record_ref_pin_span = branches_total;
        let lowered = self.lower_member_cell_branches(h, &cell, low, high);
        self.cg.record_ref_pin_span = span;
        let (branches, otherwise) = lowered?;
        statements.extend(member_select_statement(
            branches,
            &index,
            width,
            Some(otherwise),
        ));
        Ok(IrStmt::Block(statements))
    }

    fn lower_member_cell_branches(
        &mut self,
        h: NodeId,
        cell: &MemberCell,
        low: i32,
        high: i32,
    ) -> Result<CellBranches, String> {
        let mut branches = Vec::with_capacity(low.abs_diff(high) as usize + 1);
        for declared in low..=high {
            self.cg.index_pins.insert(cell.index, i128::from(declared));
            let lowered = self.lower_checked_stmt(h);
            self.cg.index_pins.remove(&cell.index);
            branches.push((declared, Some(IrStmt::Block(lowered?))));
        }
        let otherwise = self.lower_unselected_cell(h, cell, low)?;
        Ok((branches, otherwise))
    }

    /// Statement `h` where `cell` selects no cell: the member reads as an
    /// empty array of its type, which the statement may change without
    /// effect. The index is pinned to the first cell, `low`, only to find
    /// the member's type.
    fn lower_unselected_cell(
        &mut self,
        h: NodeId,
        cell: &MemberCell,
        low: i32,
    ) -> Result<IrStmt, String> {
        self.cg.index_pins.insert(cell.index, i128::from(low));
        let like = self
            .cg
            .container_of(cell.member)
            .map(|container| container.ir);
        let Some(like) = like else {
            self.cg.index_pins.remove(&cell.index);
            return Err(format!(
                "a queue, dynamic or associative member of a member-array cell selected at run time in `{}` has no array",
                self.path
            ));
        };
        let scratch = self.cg.container_temporary_like(like);
        self.cg.model.containers[scratch].initial_size = None;
        // A nonblocking write needs persistent storage to queue into; it is
        // emptied before each use instead of being declared.
        let nonblocking = matches!(
            self.cg.kind(h),
            NodeKind::Stmt(StmtKind::Assign {
                blocking: false,
                ..
            })
        );
        let start = if nonblocking {
            self.cg.model.containers[scratch].activation = false;
            IrContainerStmt::Delete(scratch)
        } else {
            IrContainerStmt::Declare(scratch)
        };
        self.cg
            .unselected_cell_containers
            .insert(cell.member, scratch);
        let lowered = self.lower_checked_stmt(h);
        self.cg.unselected_cell_containers.remove(&cell.member);
        self.cg.index_pins.remove(&cell.index);
        let mut otherwise = vec![IrStmt::Container(Box::new(start))];
        otherwise.extend(lowered?);
        Ok(IrStmt::Block(otherwise))
    }
}
