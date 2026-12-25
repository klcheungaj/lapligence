//! Control flow.

use super::super::containers::{class_key_expr, class_key_traversal};
use super::*;

impl<'c, 'a> EmitCtx<'c, 'a> {
    /// Lower a loop body under a break/continue scope.  The continue label
    /// is appended to the body's END — for every loop shape that lands on
    /// the next-iteration point (for: the increment step; while/repeat/
    /// forever: the back-edge condition test).  Returns the lowered body and
    /// the trailing break label when any `break` used it.
    pub(super) fn lower_loop_body(
        &mut self,
        body_node: NodeId,
    ) -> Result<(Vec<IrStmt>, Option<IrStmt>), String> {
        let brk = self.new_label("bk");
        let cont = self.new_label("ct");
        self.ctrl.push(CtrlScope::Loop {
            brk,
            brk_used: false,
            cont,
            cont_used: false,
        });
        let mut body = self.lower_stmt(body_node)?;
        match self.ctrl.pop() {
            Some(CtrlScope::Loop {
                brk,
                brk_used,
                cont,
                cont_used,
            }) => {
                if cont_used {
                    body.push(IrStmt::Label(cont));
                }
                if brk_used {
                    Ok((body, Some(IrStmt::Label(brk))))
                } else {
                    Ok((body, None))
                }
            }
            _ => unreachable!("loop scope stack imbalance"),
        }
    }

    /// Lower a SystemVerilog `do body while (cond)` post-test loop.  The
    /// source body runs before the condition on every iteration.  A source
    /// `continue` jumps to the label immediately before that condition, and
    /// both a false condition and a source `break` jump to the label after
    /// the enclosing forever loop.
    pub(super) fn lower_do_while(
        &mut self,
        cond_node: NodeId,
        body_node: NodeId,
    ) -> Result<Vec<IrStmt>, String> {
        let cond = self.lower_loop_condition(cond_node)?;
        let brk = self.new_label("bk");
        let cont = self.new_label("ct");
        self.ctrl.push(CtrlScope::Loop {
            brk: brk.clone(),
            brk_used: false,
            cont: cont.clone(),
            cont_used: false,
        });
        let mut body = self.lower_stmt(body_node)?;
        match self.ctrl.pop() {
            Some(CtrlScope::Loop {
                cont_used,
                brk: actual_brk,
                cont: actual_cont,
                ..
            }) => {
                debug_assert_eq!(actual_brk, brk);
                debug_assert_eq!(actual_cont, cont);
                if cont_used {
                    body.push(IrStmt::Label(cont));
                }
            }
            _ => unreachable!("loop scope stack imbalance"),
        }
        body.push(IrStmt::If {
            cond,
            then_: Vec::new(),
            els: Some(vec![IrStmt::Goto(brk.clone())]),
            check: IrUniquePriorityCheck::None,
        });
        Ok(vec![IrStmt::Forever { body }, IrStmt::Label(brk)])
    }

    /// Lower `break;` / `continue;`: an atomic jump to the innermost loop's
    /// break/continue label.  Resolution stops at an inlined-task-body
    /// boundary (a `break` can never target a loop of the CALLER) and
    /// outside a loop this is a syntax-level error that the frontend normally
    /// rejects first; kept as a clean codegen reject.
    pub(super) fn lower_break_continue(&mut self, is_break: bool) -> Result<Vec<IrStmt>, String> {
        for scope in self.ctrl.iter_mut().rev() {
            match scope {
                CtrlScope::Loop {
                    brk,
                    brk_used,
                    cont,
                    cont_used,
                } => {
                    return Ok(if is_break {
                        *brk_used = true;
                        vec![IrStmt::Goto(brk.clone())]
                    } else {
                        *cont_used = true;
                        vec![IrStmt::Goto(cont.clone())]
                    });
                }
                CtrlScope::Block => {}
                // Outside a loop, `break` in a code block ends the whole
                // randsequence (18.17.6); `continue` has no target there.
                CtrlScope::RandSequence { exit, exit_used } => {
                    if !is_break {
                        return Err(format!(
                            "`continue` in a randsequence code block outside a loop in `{}` \
                             is illegal",
                            self.path
                        ));
                    }
                    *exit_used = true;
                    return Ok(vec![IrStmt::Goto(exit.clone())]);
                }
            }
        }
        Err(format!(
            "`{}` outside a loop in `{}`",
            if is_break { "break" } else { "continue" },
            self.path
        ))
    }

    /// Disable all active invocations of the resolved block or task, including
    /// self-disable. This is not an early return from only the current call.
    pub(super) fn lower_disable(&mut self, target: Option<NodeId>) -> Result<Vec<IrStmt>, String> {
        let target = target
            .ok_or_else(|| format!("cannot resolve the target of `disable` in `{}`", self.path))?;
        let activation = self.cg.activation_target(target)?;
        let assertion = self
            .cg
            .deferred_assertion_of_label(target)
            .or_else(|| self.cg.procedural_assertion_of_label(target));
        let flush_scope = self.cg.is_outermost_procedure_scope(target);
        let mut lowered = Vec::with_capacity(2);
        if assertion.is_some() || flush_scope {
            lowered.push(IrStmt::DeferredAssertionDisable {
                target: activation,
                flush_scope,
                assertion,
            });
        }
        lowered.push(IrStmt::DisableTarget { target: activation });
        Ok(lowered)
    }
}

/// The key iterator of an associative `foreach` level.
enum AssocKeyStorage {
    Integral(ProcLocalInfo, u32, bool, bool),
    StringObject(usize),
    StringLocal(String),
    /// The handle variable: its write target and its read.
    Class(ChandleTarget, IrChandleExpr),
}

/// What a nested `foreach` evaluates again at each bound test and key step
/// (decision S12-D1): the computed handles of its array, and a selection
/// of the array that calls a subroutine (`foreach (aa[f()][k])`).
#[derive(Default)]
struct StepEvaluation {
    /// Assignments of the handle locals, declared null before the loop.
    refresh: Vec<IrStmt>,
    /// The selection calls a subroutine, so each step binds it again.
    called_selection: bool,
}

/// The null declarations of the handle locals `handles` declares, and the
/// assignments that evaluate the handles again at each traversal step.
fn refreshed_handles(handles: Vec<IrStmt>) -> Result<(Vec<IrStmt>, Vec<IrStmt>), String> {
    let mut declarations = Vec::with_capacity(handles.len());
    let mut refresh = Vec::with_capacity(handles.len());
    for handle in handles {
        let IrStmt::Object(object) = handle else {
            return Err("a computed `foreach` handle is not a handle declaration".to_owned());
        };
        let IrObjectStmt::ChandleDeclareLocal(name, Some(value)) = *object else {
            return Err("a computed `foreach` handle is not a handle declaration".to_owned());
        };
        declarations.push(IrStmt::Object(Box::new(IrObjectStmt::ChandleDeclareLocal(
            name.clone(),
            None,
        ))));
        refresh.push(IrStmt::Object(Box::new(IrObjectStmt::ChandleAssignLocal(
            name, value,
        ))));
    }
    Ok((declarations, refresh))
}

/// `cond` evaluated after the statements `before`.
fn sequenced(before: &[IrStmt], cond: IrExpr) -> IrExpr {
    if before.is_empty() {
        return cond;
    }
    let (width, signed) = (cond.width, cond.signed);
    IrExpr::new(
        IrExprKind::Sequence(Box::new(crate::sim::ir::IrSequenceExpr {
            statements: before.to_vec(),
            value: cond,
        })),
        width,
        signed,
        None,
    )
}

fn foreach_local_read(info: &ProcLocalInfo) -> IrExpr {
    IrExpr::new(
        IrExprKind::LocalRead(info.c_name.clone()),
        info.width,
        info.signed,
        None,
    )
}

fn foreach_local_lhs(info: &ProcLocalInfo) -> IrLhs {
    IrLhs::WholeRef {
        addr: format!("&{}", info.c_name),
        width: info.width,
        signed: info.signed,
        two_state: info.two_state,
        shortreal: false,
    }
}

impl Codegen<'_> {
    /// The report identity of the deferred assertion a `disable` target
    /// names (SV 16.4.4). Slang wraps a labeled assertion in a named block
    /// holding the assertion and its empty label scope.
    pub(in super::super) fn deferred_assertion_of_label(&self, target: NodeId) -> Option<u64> {
        if !matches!(self.kind(target), NodeKind::Stmt(StmtKind::Begin)) {
            return None;
        }
        let mut found = None;
        for child in &self.node(target).children {
            match self.kind(*child) {
                NodeKind::Stmt(StmtKind::ImmediateAssertion { deferred: true, .. })
                    if found.is_none() =>
                {
                    found = Some(child.index() as u64)
                }
                NodeKind::Stmt(StmtKind::Begin) if self.node(*child).children.is_empty() => {}
                _ => return None,
            }
        }
        found
    }

    /// The identity of the procedural concurrent assertion a `disable`
    /// target names: disabling it clears its pending instances from every
    /// procedural assertion queue (SV 16.15.6.4). Slang wraps a labeled
    /// assertion in a named block like a deferred one.
    pub(in super::super) fn procedural_assertion_of_label(&self, target: NodeId) -> Option<u64> {
        if !matches!(self.kind(target), NodeKind::Stmt(StmtKind::Begin)) {
            return None;
        }
        let mut found = None;
        for child in &self.node(target).children {
            match self.kind(*child) {
                NodeKind::Stmt(StmtKind::ConcurrentAssertion { kind, .. })
                    if found.is_none() && *kind != ConcurrentAssertionKind::Expect =>
                {
                    found = Some(child.index() as u64)
                }
                NodeKind::Stmt(StmtKind::Begin) if self.node(*child).children.is_empty() => {}
                _ => return None,
            }
        }
        found
    }

    /// Whether `target` is the outermost scope of a procedure: the block a
    /// procedure executes, possibly behind its leading timing control
    /// (`always @(a) begin : b ... end`). Disabling it flushes the deferred
    /// assertion report queue (SV 16.4.4); inner scopes and tasks do not.
    pub(in super::super) fn is_outermost_procedure_scope(&self, target: NodeId) -> bool {
        if !matches!(self.kind(target), NodeKind::Stmt(StmtKind::Begin)) {
            return false;
        }
        let mut node = self.node(target).parent;
        while let Some(id) = node {
            match self.kind(id) {
                NodeKind::Process { .. } => return true,
                NodeKind::Stmt(StmtKind::EventControl { .. } | StmtKind::DelayControl { .. }) => {
                    node = self.node(id).parent
                }
                _ => return false,
            }
        }
        false
    }
}

impl EmitCtx<'_, '_> {
    /// Lower a `case ... matches` statement. The selector is captured before
    /// any item pattern is evaluated, then each pattern/filter pair is tested
    /// in source order until the first definitely true item.
    pub(super) fn lower_pattern_case(&mut self, h: NodeId) -> Result<Vec<IrStmt>, String> {
        let (case_type, check, selector, items, default) = match self.cg.kind(h) {
            NodeKind::Stmt(StmtKind::PatternCase {
                case_type,
                check,
                selector,
                items,
                default,
            }) => (*case_type, *check, *selector, items, *default),
            _ => unreachable!("non-pattern-case passed to lower_pattern_case"),
        };
        let match_kind = match case_type {
            DbCaseKind::Exact => crate::sim::ir::IrPatternMatchKind::Exact,
            DbCaseKind::X => crate::sim::ir::IrPatternMatchKind::Casex,
            DbCaseKind::Z => crate::sim::ir::IrPatternMatchKind::Casez,
            DbCaseKind::Inside | DbCaseKind::Unsupported => {
                return Err(format!(
                    "pattern case inside matching is unsupported in `{}`",
                    self.path
                ));
            }
        };
        // A selector beyond packed capacity is matched column by column
        // (RTL-101). Storage is read in place unless an item filter could
        // change it before a later item is tested; any other selector is
        // evaluated once into a temporary.
        let mut prelude = Vec::new();
        let column_source = if self.cg.record_columns
            && (self
                .cg
                .column_record_storage(self.cg.p30_unwrap_cast(selector))
                .is_some()
                || self.cg.column_record_type(selector))
        {
            match self
                .cg
                .column_record_storage(self.cg.p30_unwrap_cast(selector))
            {
                Some(value) if items.iter().all(|item| item.filter.is_none()) => Some(value),
                _ => {
                    let descriptor = self
                        .cg
                        .query_descriptor(selector)
                        .cloned()
                        .ok_or("pattern case selector has no type")?;
                    Some(self.cg.record_snapshot(
                        &self.path,
                        &descriptor,
                        selector,
                        &mut prelude,
                    )?)
                }
            }
        } else {
            None
        };
        // A selector without a packed payload (a tagged union with native
        // members, or a string/real/handle value) is read in place by each
        // item's native pattern test (SIM-007).
        let native_source = column_source.is_none()
            && (self.cg.native_tagged_root(selector).is_some()
                || self
                    .cg
                    .query_descriptor(selector)
                    .is_some_and(|descriptor| {
                        matches!(
                            descriptor.shape,
                            TypeShape::String | TypeShape::Real { .. } | TypeShape::Opaque { .. }
                        )
                    }));
        let selector_value = if column_source.is_some() || native_source {
            IrExpr::new(
                IrExprKind::Const(
                    IrConst::packed(vec![0], vec![], vec![], 1, false, None)
                        .map_err(|error| error.to_string())?,
                ),
                1,
                false,
                None,
            )
        } else {
            self.cg.lower_expr(&self.path, selector)?
        };
        if selector_value.is_real() {
            return Err(format!(
                "pattern case selector must be integral in `{}`",
                self.path
            ));
        }
        let selector_name = self.new_label("pattern_case");
        let selector_read = IrExpr::new(
            IrExprKind::LocalRead(selector_name.clone()),
            selector_value.width,
            selector_value.signed,
            None,
        );
        let mut branches = Vec::with_capacity(items.len());
        for item in items {
            let mut condition = if let Some(value) = &column_source {
                self.cg
                    .lower_column_pattern(&self.path, value, item.pattern, match_kind)?
            } else if native_source {
                self.cg
                    .lower_native_pattern(&self.path, selector, item.pattern, match_kind)?
                    .ok_or_else(|| format!("unsupported pattern case item in `{}`", self.path))?
            } else {
                self.cg.lower_pattern_value(
                    &self.path,
                    selector,
                    item.pattern,
                    selector_read.clone(),
                    match_kind,
                )?
            };
            if let Some(filter) = item.filter {
                let filter = self.cg.lower_boolean_expr(&self.path, filter)?;
                condition = cmp_expr_ir(IrBinOp::LogAnd, condition, filter);
            }
            branches.push((condition, self.lower_stmt(item.body)?));
        }
        let mut tail = default.map(|body| self.lower_stmt(body)).transpose()?;
        let qualifier = lower_unique_priority_check(check, self.cg.origin(h));
        for (condition, body) in branches.into_iter().rev() {
            tail = Some(vec![IrStmt::If {
                cond: condition,
                then_: body,
                els: tail,
                check: IrUniquePriorityCheck::None,
            }]);
        }
        if tail.is_none() && !qualifier.is_none() {
            // A qualified pattern case may contain only a default arm. Keep a
            // false candidate so the qualifier still reports no-match when no
            // default exists, and suppresses that diagnostic when it does.
            tail = Some(vec![IrStmt::If {
                cond: IrExpr::new(
                    IrExprKind::Const(IrConst {
                        bits: vec![0],
                        x: vec![0],
                        z: vec![0],
                        width: 1,
                        signed: false,
                        real: None,
                        fill: None,
                    }),
                    1,
                    false,
                    None,
                ),
                then_: Vec::new(),
                els: tail,
                check: qualifier,
            }]);
        } else if let Some([IrStmt::If { check, .. }]) = tail.as_deref_mut() {
            *check = qualifier;
        }
        let mut lowered = prelude;
        if column_source.is_none() && !native_source {
            lowered.push(IrStmt::DeclLocal {
                name: selector_name,
                width: selector_value.width,
                signed: selector_value.signed,
                two_state: false,
                init: Some(Box::new(selector_value)),
            });
        }
        if let Some(tail) = tail {
            lowered.extend(tail);
        }
        Ok(lowered)
    }

    /// One weighted random selection: the signed 32-bit index of the chosen
    /// weight, or -1. Weights are lowered self-determined in source order; a
    /// `None` weight is 1 (an unweighted randsequence rule, 18.17.1). `strict`
    /// makes a negative or unknown weight a run-time error (randsequence).
    pub(super) fn lower_weighted_selection(
        &mut self,
        weights: &[Option<NodeId>],
        origin: crate::sim::semantic::Origin,
        strict: bool,
        what: &str,
    ) -> Result<IrExpr, String> {
        let mut lowered = Vec::with_capacity(weights.len());
        let mut widest = 0u32;
        for weight in weights {
            let weight = match weight {
                Some(weight) => self.cg.lower_expr(&self.path, *weight)?,
                None => {
                    let one = IrConst::packed(vec![1], vec![], vec![], 1, false, None)
                        .map_err(|error| error.to_string())?;
                    IrExpr::new(IrExprKind::Const(one), 1, false, None)
                }
            };
            if weight.is_real() || weight.width == 0 {
                return Err(format!(
                    "{what} weight must be an integral value in `{}`",
                    self.path
                ));
            }
            widest = widest.max(weight.width);
            lowered.push(weight);
        }
        // The sum of n weights needs ceil(log2(n)) bits beyond the widest one
        // to be exact, so the draw never sees a wrapped total.
        let spare = usize::BITS - (weights.len().max(1) - 1).leading_zeros();
        let sum_width = widest.saturating_add(spare);
        if sum_width >= crate::sim::emit_c::LLG_WIDTH_LIMIT {
            let message = format!(
                "{what} in `{}`: the exact weight sum of {} items with {widest}-bit weights \
                 needs {sum_width} bits, but packed values must be narrower than {} bits",
                self.path,
                weights.len(),
                crate::sim::emit_c::LLG_WIDTH_LIMIT
            );
            return Err(match &origin {
                crate::sim::semantic::Origin::Source {
                    path, line, column, ..
                } => {
                    crate::sim::codegen::error::located(&format!("{path}:{line}:{column}"), message)
                }
                crate::sim::semantic::Origin::Synthetic { reason } => {
                    format!("{message} ({reason})")
                }
            });
        }
        self.cg.model.random.threads = true;
        Ok(IrExpr::new(
            IrExprKind::SysFunc(Box::new(IrSysFunc::Randcase {
                weights: lowered,
                sum_width,
                origin,
                strict,
            })),
            32,
            true,
            None,
        ))
    }

    /// `randcase` (IEEE 1800-2009 18.16): one runtime selection over the
    /// weights, then an ordinary case over the chosen index, so each body is
    /// lowered by the common statement path and waits, forks, `return` and
    /// `disable` inside it need no special handling.
    pub(super) fn lower_randcase(&mut self, h: NodeId) -> Result<Vec<IrStmt>, String> {
        let items = match self.cg.kind(h) {
            NodeKind::Stmt(StmtKind::RandCase { items }) => items,
            _ => unreachable!("non-randcase passed to lower_randcase"),
        };
        let origin = self.cg.origin(h);
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let weights = items
            .iter()
            .map(|item| Some(item.weight))
            .collect::<Vec<_>>();
        let selection = self.lower_weighted_selection(&weights, origin, false, "randcase")?;
        let name = self.new_label("randcase");
        let selector = IrStmt::DeclLocal {
            name: name.clone(),
            width: 32,
            signed: true,
            two_state: false,
            init: Some(Box::new(selection)),
        };
        let mut ir_items = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let index = u64::try_from(index).map_err(|error| error.to_string())?;
            let constant = IrConst::packed(vec![index], vec![], vec![], 32, true, None)
                .map_err(|error| error.to_string())?;
            ir_items.push(IrCaseItem {
                exprs: vec![IrExpr::new(IrExprKind::Const(constant), 32, true, None)],
                body: self.lower_stmt(item.body)?,
            });
        }
        Ok(vec![
            selector,
            IrStmt::Case {
                sel: IrExpr::new(IrExprKind::LocalRead(name), 32, true, None),
                kind: IrCaseKind::Exact,
                items: ir_items,
                check: IrUniquePriorityCheck::None,
            },
        ])
    }

    pub(super) fn lower_case(&mut self, h: NodeId) -> Result<Vec<IrStmt>, String> {
        let (case_type, check, items) = match self.cg.kind(h) {
            NodeKind::Stmt(StmtKind::Case {
                case_type,
                check,
                items,
            }) => (*case_type, *check, items),
            _ => unreachable!("non-case passed to lower_case"),
        };
        let qualifier = lower_unique_priority_check(check, self.cg.origin(h));
        let sel = self
            .cg
            .node(h)
            .children
            .first()
            .copied()
            .ok_or_else(|| "case without selector".to_string())?;
        self.lower_case_items(case_type, qualifier, sel, items, None)
    }

    /// The body of item `item`: the next of `lowered` when the caller
    /// lowered the bodies already (a randsequence case production generates
    /// production items rather than statements), else its statement.
    fn case_item_body(
        &mut self,
        item: &crate::core::db::CaseItem,
        lowered: &mut Option<std::vec::IntoIter<Vec<IrStmt>>>,
    ) -> Result<Vec<IrStmt>, String> {
        if let Some(lowered) = lowered {
            return lowered
                .next()
                .ok_or_else(|| "case item has no lowered body".to_owned());
        }
        match item.body {
            Some(stmt) => self.lower_stmt(stmt),
            None => Ok(Vec::new()),
        }
    }

    /// A `case` over `items` with selector `sel`; see [`Self::case_item_body`]
    /// for `lowered`.
    pub(super) fn lower_case_items(
        &mut self,
        case_type: DbCaseKind,
        qualifier: IrUniquePriorityCheck,
        sel: NodeId,
        items: &[crate::core::db::CaseItem],
        mut lowered: Option<std::vec::IntoIter<Vec<IrStmt>>>,
    ) -> Result<Vec<IrStmt>, String> {
        // A string selector compares items as strings (SV 11.4.5, 12.5); an
        // ordinary item list is the same membership test as `case inside`
        // without ranges, so both share the string lowering.
        if matches!(case_type, DbCaseKind::Inside | DbCaseKind::Exact)
            && self.cg.is_string_expr(&self.path, sel)
        {
            let selector = self.cg.lower_string(&self.path, sel)?;
            return self.lower_case_inside_string(items, selector, qualifier, lowered);
        }
        let mut sel_ir = self.cg.lower_expr(&self.path, sel)?;
        if case_type == DbCaseKind::Inside {
            return self.lower_case_inside(items, sel_ir, qualifier, lowered);
        }
        // `casez` and `casex` keep wildcard matching per LRM 12.5.1 instead
        // of degrading to exact equality.
        let kind = match case_type {
            DbCaseKind::Exact => IrCaseKind::Exact,
            DbCaseKind::X => IrCaseKind::Casex,
            DbCaseKind::Z => IrCaseKind::Casez,
            other => {
                return Err(format!(
                    "unsupported case type {other:?} in `{}`",
                    self.path
                ))
            }
        };
        let mut ir_items = Vec::with_capacity(items.len());
        let mut common_width = sel_ir.width;
        let mut common_signed = sel_ir.signed;
        let mut has_real = sel_ir.is_real();
        for item in items.iter() {
            let mut exprs = Vec::with_capacity(item.exprs.len());
            for e in &item.exprs {
                let c = self.cg.lower_expr(&self.path, *e)?;
                has_real |= c.is_real();
                common_width = common_width.max(c.width);
                common_signed &= c.signed;
                exprs.push(c);
            }
            let body = self.case_item_body(item, &mut lowered)?;
            ir_items.push(IrCaseItem { exprs, body });
        }
        if has_real {
            if case_type != DbCaseKind::Exact {
                return Err(format!(
                    "real-valued case forms require ordinary `case` in `{}`",
                    self.path
                ));
            }
            // A case selector is evaluated once, including a side-effecting
            // function call and even a case containing only a default item.
            let selector_name = self.new_label("real_case");
            let selector_init = IrStmt::DeclLocal {
                name: selector_name.clone(),
                width: sel_ir.width,
                signed: sel_ir.signed,
                two_state: false,
                init: Some(Box::new(sel_ir.clone())),
            };
            sel_ir = IrExpr::new(
                IrExprKind::LocalRead(selector_name),
                sel_ir.width,
                sel_ir.signed,
                None,
            );
            if !qualifier.is_none() {
                return Ok(vec![
                    selector_init,
                    IrStmt::Case {
                        sel: sel_ir,
                        kind: IrCaseKind::Real,
                        items: ir_items,
                        check: qualifier,
                    },
                ]);
            }
            let mut default = None;
            let mut branches = Vec::new();
            for item in ir_items {
                if item.exprs.is_empty() {
                    if default.replace(item.body).is_some() {
                        return Err(format!(
                            "case has multiple default items in `{}`",
                            self.path
                        ));
                    }
                    continue;
                }
                let mut condition = None;
                for expression in item.exprs {
                    let matched =
                        common_cmp_expr_ir(IrBinOp::Eq, sel_ir.clone(), expression, &self.path)?;
                    condition = Some(match condition {
                        Some(previous) => cmp_expr_ir(IrBinOp::LogOr, previous, matched),
                        None => matched,
                    });
                }
                branches.push((condition.expect("non-empty case item"), item.body));
            }
            let mut tail = default.unwrap_or_default();
            for (condition, body) in branches.into_iter().rev() {
                tail = vec![IrStmt::If {
                    cond: condition,
                    then_: body,
                    els: (!tail.is_empty()).then_some(tail),
                    check: IrUniquePriorityCheck::None,
                }];
            }
            tail.insert(0, selector_init);
            return Ok(tail);
        }
        // Ordinary case/casez/casex operands share one context-determined
        // maximum width. This is especially visible for an unbased unsized
        // fill selector: case ('1) with four- and eight-bit items compares an
        // eight-bit all-ones value against every item (LRM 1800-2009 §12.5).
        sel_ir = checked_operand_with_context(
            sel_ir,
            common_width,
            common_signed,
            &self.path,
            "case comparison context",
        )?;
        for item in &mut ir_items {
            for expr in &mut item.exprs {
                *expr = checked_operand_with_context(
                    expr.clone(),
                    common_width,
                    common_signed,
                    &self.path,
                    "case comparison context",
                )?;
            }
        }
        Ok(vec![IrStmt::Case {
            sel: sel_ir,
            kind,
            items: ir_items,
            check: qualifier,
        }])
    }

    fn lower_case_inside(
        &mut self,
        items: &[crate::core::db::CaseItem],
        selector: IrExpr,
        check: IrUniquePriorityCheck,
        mut lowered: Option<std::vec::IntoIter<Vec<IrStmt>>>,
    ) -> Result<Vec<IrStmt>, String> {
        let selector_name = self.new_label("ci");
        let selector_width = selector.width;
        let selector_signed = selector.signed;
        let selector_read = IrExpr::new(
            IrExprKind::LocalRead(selector_name.clone()),
            selector_width,
            selector_signed,
            None,
        );
        let mut branches = Vec::new();
        let mut ir_items = Vec::new();
        let mut default = None;
        for item in items {
            let body = self.case_item_body(item, &mut lowered)?;
            if item.exprs.is_empty() {
                if !check.is_none() {
                    ir_items.push(IrCaseItem {
                        exprs: Vec::new(),
                        body,
                    });
                    continue;
                }
                if default.replace(body).is_some() {
                    return Err(format!(
                        "case inside has multiple default items in `{}`",
                        self.path
                    ));
                }
                continue;
            }

            let path = &self.path;
            let condition = self.cg.with_set_arrays(|cg| {
                let items = cg.lower_inside_items(path, &item.exprs)?;
                // An item with an effect at its place compares in member
                // order (decision EO-D2).
                if item
                    .exprs
                    .iter()
                    .any(|expression| cg.in_place_member_effect(*expression))
                {
                    return Codegen::inside_in_order(path, &selector_read, items);
                }
                Ok(IrExpr::new(
                    IrExprKind::Inside {
                        value: Box::new(selector_read.clone()),
                        items,
                    },
                    1,
                    false,
                    None,
                ))
            })?;
            if !check.is_none() {
                ir_items.push(IrCaseItem {
                    exprs: vec![condition],
                    body,
                });
                continue;
            }
            branches.push((condition, body));
        }

        if !check.is_none() {
            return Ok(vec![
                IrStmt::DeclLocal {
                    name: selector_name,
                    width: selector_width,
                    signed: selector_signed,
                    two_state: false,
                    init: Some(Box::new(selector)),
                },
                IrStmt::Case {
                    sel: selector_read,
                    kind: IrCaseKind::Inside,
                    items: ir_items,
                    check,
                },
            ]);
        }

        let mut tail = default;
        for (cond, then_) in branches.into_iter().rev() {
            tail = Some(vec![IrStmt::If {
                cond,
                then_,
                els: tail,
                check: IrUniquePriorityCheck::None,
            }]);
        }
        let mut lowered = vec![IrStmt::DeclLocal {
            name: selector_name,
            width: selector_width,
            signed: selector_signed,
            two_state: false,
            init: Some(Box::new(selector)),
        }];
        lowered.extend(tail.unwrap_or_default());
        Ok(lowered)
    }

    fn lower_case_inside_string(
        &mut self,
        items: &[crate::core::db::CaseItem],
        selector: IrStringExpr,
        check: IrUniquePriorityCheck,
        mut lowered: Option<std::vec::IntoIter<Vec<IrStmt>>>,
    ) -> Result<Vec<IrStmt>, String> {
        let selector_name = self.new_label("cis");
        let selector_read = IrStringExpr::LocalRead(selector_name.clone());
        let mut branches = Vec::new();
        let mut ir_items = Vec::new();
        let mut default = None;
        for item in items {
            let body = self.case_item_body(item, &mut lowered)?;
            if item.exprs.is_empty() {
                if !check.is_none() {
                    ir_items.push(IrCaseItem {
                        exprs: Vec::new(),
                        body,
                    });
                    continue;
                }
                if default.replace(body).is_some() {
                    return Err(format!(
                        "case inside has multiple default items in `{}`",
                        self.path
                    ));
                }
                continue;
            }
            let path = &self.path;
            let condition = self.cg.with_set_arrays(|cg| {
                Ok(object_query(
                    IrObjectQuery::StringInside {
                        value: selector_read.clone(),
                        items: cg.lower_inside_string_items(path, &item.exprs)?,
                    },
                    1,
                    false,
                ))
            })?;
            if !check.is_none() {
                ir_items.push(IrCaseItem {
                    exprs: vec![condition],
                    body,
                });
                continue;
            }
            branches.push((condition, body));
        }
        // A qualified string `case inside` has no packed selector to compare
        // against, so the runtime qualifier walks the membership predicates as
        // `Inside` case items and evaluates the selector exactly once through
        // the captured string local.
        if !check.is_none() {
            return Ok(vec![
                IrStmt::DeclString {
                    name: selector_name,
                    init: Some(selector),
                },
                IrStmt::Case {
                    sel: loop_index_expr(0),
                    kind: IrCaseKind::Inside,
                    items: ir_items,
                    check,
                },
            ]);
        }
        let mut tail = default;
        for (cond, then_) in branches.into_iter().rev() {
            tail = Some(vec![IrStmt::If {
                cond,
                then_,
                els: tail,
                check: IrUniquePriorityCheck::None,
            }]);
        }
        let mut lowered = vec![IrStmt::DeclString {
            name: selector_name,
            init: Some(selector),
        }];
        lowered.extend(tail.unwrap_or_default());
        Ok(lowered)
    }

    pub(super) fn lower_for(&mut self, h: NodeId) -> Result<Vec<IrStmt>, String> {
        let (vars, init, cond, incr, body) = match self.cg.kind(h) {
            NodeKind::Stmt(StmtKind::For {
                vars,
                init,
                cond,
                incr,
                body,
            }) => (vars.clone(), init.clone(), *cond, incr.clone(), *body),
            _ => unreachable!("non-for passed to lower_for"),
        };
        let mut declarations = Vec::with_capacity(vars.len());
        for variable in vars {
            let info = self.cg.collect_loop_var(&self.path, variable)?;
            declarations.push(IrStmt::DeclLocal {
                name: info.c_name,
                width: info.width,
                signed: info.signed,
                two_state: info.two_state,
                init: default_real_local_initializer(info.width),
            });
        }
        let init_stmts = self.lower_for_initializers(&init)?;
        let cond_ir = self.lower_loop_condition(cond)?;
        let (body_stmts, brk) = self.lower_loop_body(body)?;
        let incr_stmts = self.lower_for_steps(&incr)?;
        // `continue` must run the increment before the condition test: its
        // label sits at the END of the body, and the emitter renders the
        // body BEFORE the incr statements inside the C `for`.
        let mut loop_stmts = vec![IrStmt::For {
            init: init_stmts,
            cond: cond_ir,
            incr: incr_stmts,
            body: body_stmts,
        }];
        // The break label trails the whole construct.
        loop_stmts.extend(brk);
        if declarations.is_empty() {
            Ok(loop_stmts)
        } else {
            declarations.extend(loop_stmts);
            Ok(vec![IrStmt::Block(declarations)])
        }
    }

    /// Lower for-loop header item `item` with the views of unpacked
    /// interface members it names bound before it runs, as a statement binds
    /// them.
    fn with_header_views(
        &mut self,
        item: NodeId,
        lower: impl FnOnce(&mut Self) -> Result<IrStmt, String>,
    ) -> Result<IrStmt, String> {
        // The item runs its nested assignments first, as a statement does
        // (decision EO-D1).
        let (hoists, outer_hoists) = self.begin_hoisting(item);
        let staged = self.cg.stage_interface_views(&self.path, item, false);
        let lowered = staged.and_then(|staged| {
            let lowered =
                self.lower_hoisted(&hoists, |ctx| lower(ctx).map(|statement| vec![statement]));
            let Some(mut statements) = staged else {
                return lowered;
            };
            let ended = self.cg.end_interface_views();
            statements.extend(lowered?);
            ended?;
            Ok(vec![IrStmt::Block(statements)])
        });
        self.cg.pending_hoists = outer_hoists;
        let mut lowered = lowered?;
        Ok(if lowered.len() == 1 {
            lowered.remove(0)
        } else {
            IrStmt::Block(lowered)
        })
    }

    fn lower_for_initializers(&mut self, init: &[NodeId]) -> Result<Vec<IrStmt>, String> {
        let mut init_stmts = Vec::with_capacity(init.len());
        for s in init {
            match self.cg.kind(*s) {
                NodeKind::Stmt(StmtKind::Assign { .. }) => {
                    init_stmts
                        .push(self.with_header_views(*s, |this| this.lower_assignment(*s, true))?);
                }
                NodeKind::Expr(ExprKind::Operation { op, operands, .. }) => {
                    let op = *op;
                    validate_operation_arity(op, operands.len(), &self.path)?;
                    let [lhs, rhs] = operands.as_slice() else {
                        return Err(format!(
                            "for-loop assignment initializer in `{}` requires two operands",
                            self.path
                        ));
                    };
                    let (lhs, rhs) = (*lhs, *rhs);
                    init_stmts.push(self.with_header_views(*s, |this| {
                        this.lower_assignment_operands(lhs, rhs, true, op, true)
                    })?);
                }
                other => {
                    return Err(format!(
                        "unsupported for-loop initializer in `{}` (node kind {other:?})",
                        self.path
                    ))
                }
            }
        }
        Ok(init_stmts)
    }

    fn lower_for_steps(&mut self, incr: &[NodeId]) -> Result<Vec<IrStmt>, String> {
        let mut incr_stmts = Vec::with_capacity(incr.len());
        for s in incr {
            match self.cg.kind(*s) {
                NodeKind::Stmt(StmtKind::Assign { .. }) => {
                    incr_stmts
                        .push(self.with_header_views(*s, |this| this.lower_assignment(*s, true))?);
                }
                NodeKind::Expr(ExprKind::Operation { op, operands, .. })
                    if !matches!(
                        *op,
                        Operation::PostIncrement
                            | Operation::PreIncrement
                            | Operation::PostDecrement
                            | Operation::PreDecrement
                    ) =>
                {
                    let op = *op;
                    validate_operation_arity(op, operands.len(), &self.path)?;
                    let [lhs, rhs] = operands.as_slice() else {
                        return Err(format!(
                            "for-loop assignment increment in `{}` requires two operands",
                            self.path
                        ));
                    };
                    let (lhs, rhs) = (*lhs, *rhs);
                    incr_stmts.push(self.with_header_views(*s, |this| {
                        this.lower_assignment_operands(lhs, rhs, true, op, true)
                    })?);
                }
                NodeKind::Expr(ExprKind::Operation { op, operands, .. })
                    if matches!(
                        *op,
                        Operation::PostIncrement
                            | Operation::PreIncrement
                            | Operation::PostDecrement
                            | Operation::PreDecrement
                    ) =>
                {
                    let (op, operands) = (*op, operands.clone());
                    incr_stmts
                        .push(self.with_header_views(*s, |this| this.lower_inc_dec(op, &operands))?)
                }
                NodeKind::FuncCall { is_task: false, .. } => {
                    // IEEE 1800-2009 12.7.1 admits function calls as steps.
                    // Use the statement-call owner for discarded results,
                    // reference arguments and output/inout copy-out. Keeping
                    // the call here (not in the body) also makes continue run
                    // every step exactly once in source order.
                    incr_stmts.extend(self.lower_stmt(*s)?);
                }
                NodeKind::FuncCall { is_task: true, .. } => {
                    return Err(format!(
                        "for-loop step in `{}` requires a function call, not a task",
                        self.path
                    ));
                }
                other => {
                    return Err(format!(
                        "unsupported for-loop increment in `{}` (node kind {other:?})",
                        self.path
                    ))
                }
            }
        }
        Ok(incr_stmts)
    }

    /// `foreach` with several slots over resizable container `container`
    /// (SV 12.7.3): one loop per named slot, outermost first. A queue or
    /// dynamic-array level counts to the size of the element its outer loop
    /// variables select, re-read at every test; an associative level walks
    /// its keys, through an alias of the nested array when it is an inner
    /// one; a fixed level counts between its declared bounds. An omitted
    /// slot has no loop, so no dynamic level can sit below it. `steps`
    /// says what each bound test and key step evaluates again.
    #[allow(clippy::too_many_arguments)]
    fn lower_nested_container_foreach(
        &mut self,
        h: NodeId,
        array: NodeId,
        (container, prefix): (usize, Vec<NodeId>),
        vars: &[Option<NodeId>],
        dimensions: &[Option<(i32, i32)>],
        body: NodeId,
        steps: &StepEvaluation,
    ) -> Result<Vec<IrStmt>, String> {
        // A level's `rebinds` bind its storage again from a called
        // selection, through the aliases above it, before each bound test
        // or key step.
        enum Level {
            Counted {
                local: ProcLocalInfo,
                size: IrContainerExpr,
                bind: Option<IrStmt>,
                rebinds: Vec<IrStmt>,
            },
            Keyed {
                storage: usize,
                key: AssocKeyStorage,
                bind: Option<IrStmt>,
                rebinds: Vec<IrStmt>,
                first: String,
            },
            Fixed(ProcLocalInfo, i32, i32, bool),
        }
        let name = self.cg.node(array).name.clone();
        let mut declarations = Vec::new();
        let mut levels = Vec::with_capacity(vars.len());
        // The storage the next level selects into and its selection so far.
        // `prefix` holds the indices of the nested element the loop's array
        // expression selects (`foreach (aq[5][i])`), read at every test like
        // the loop variables of outer levels.
        let selected_element = !prefix.is_empty();
        let (mut storage, mut indices, mut key) = (container, Vec::new(), None);
        for index in prefix {
            if !indices.is_empty() {
                if let Some(nested @ IrContainerElement::Container { key: Some(_), .. }) =
                    self.cg.container_element_type(storage, indices.len())
                {
                    if steps.called_selection {
                        return Err(format!(
                            "`foreach` over an element of `{name}` in `{}` calls a subroutine in a selection through an associative level; assign the element to a variable first",
                            self.path
                        ));
                    }
                    let (alias, bind) = self.bind_nested_element(
                        storage,
                        std::mem::take(&mut indices),
                        None,
                        &nested,
                    )?;
                    declarations.push(bind);
                    storage = alias;
                }
            }
            // A string-keyed element is selected by its key (`sf["x"]`).
            if indices.is_empty()
                && key.is_none()
                && self.cg.model.containers[storage].kind
                    == (IrContainerKind::Associative {
                        key: IrAssocKey::String,
                    })
            {
                key = Some(self.cg.lower_string(&self.path, index)?);
                continue;
            }
            if key.is_some() {
                return Err(format!(
                    "`foreach` over an element of `{name}` in `{}` selects below a string key; assign the element to a variable first",
                    self.path
                ));
            }
            let index = if indices.is_empty() {
                self.cg
                    .lower_container_top_index(&self.path, storage, index)?
            } else {
                self.cg.lower_container_index(&self.path, index)?
            };
            indices.push(index);
        }
        let mut omitted = false;
        // The binds that derive `storage` from a called selection.
        let mut chain = Vec::new();
        // The loop variables of the fixed levels inside the selected element
        // (`j` of `foreach (af[3][j, i])` on `int af[int][2][$]`): they select
        // the cell of the element's fixed array the levels below size or walk.
        let mut cell = Vec::new();
        for (depth, variable) in vars.iter().enumerate() {
            if let Some(&Some((left, right))) = dimensions.get(depth) {
                // The outermost dimension of a fixed view of containers
                // selects the element the levels below size or walk.
                let selects = depth == 0 && !selected_element && self.cg.is_fixed_view(storage);
                let selected = indices.len() + usize::from(key.is_some());
                let in_element = !selects
                    && selected > 0
                    && matches!(
                        self.cg.container_element_type(storage, selected),
                        Some(IrContainerElement::FixedArray { element, .. })
                            if matches!(*element, IrContainerElement::Container { .. })
                    );
                if let Some(variable) = variable {
                    let local = self.foreach_integral_local(*variable)?;
                    declarations.push(self.foreach_local_decl(*variable, &local));
                    if selects {
                        let index = IrExpr::resize_to(foreach_local_read(&local), 32, true);
                        indices.push(self.cg.fixed_view_position(storage, index));
                    }
                    if in_element {
                        cell.push(IrExpr::resize_to(foreach_local_read(&local), 32, true));
                    }
                    let shared = self.cg.shared_locals.contains(variable);
                    levels.push(Level::Fixed(local, left, right, shared));
                } else if selects || in_element {
                    omitted = true;
                }
                continue;
            }
            let Some(variable) = variable else {
                omitted = true;
                continue;
            };
            if omitted {
                return Err(format!(
                    "`foreach` over nested container `{name}` in `{}` cannot omit a dimension",
                    self.path
                ));
            }
            let mut selected = indices.len() + usize::from(key.is_some());
            let mut bind = None;
            if !cell.is_empty() {
                let Some(IrContainerElement::FixedArray {
                    dimensions: cell_dimensions,
                    element: nested,
                }) = self.cg.container_element_type(storage, selected)
                else {
                    return Err(format!(
                        "`foreach` over `{name}` in `{}` names a dimension its element does not have",
                        self.path
                    ));
                };
                if cell_dimensions.len() != cell.len() || steps.called_selection {
                    return Err(format!(
                        "`foreach` over `{name}` in `{}` selects a fixed level of its element only in part, or through a call; assign the element to a variable first",
                        self.path
                    ));
                }
                let root = IrChandleExpr::ItemElement {
                    base: Box::new(IrChandleExpr::ContainerElement {
                        container: storage,
                        indices: std::mem::take(&mut indices),
                        key: key.take().map(Box::new),
                        write: false,
                    }),
                    items: Vec::new(),
                    indices: std::mem::take(&mut cell),
                    dimensions: cell_dimensions,
                };
                let (alias, statement) = self.bind_located_container(root, &nested)?;
                bind = Some(statement);
                storage = alias;
                selected = 0;
            }
            if selected > 0 {
                match self.cg.container_element_type(storage, selected) {
                    Some(nested @ IrContainerElement::Container { key: Some(_), .. }) => {
                        let (alias, statement) = self.bind_nested_element(
                            storage,
                            std::mem::take(&mut indices),
                            key.take(),
                            &nested,
                        )?;
                        bind = Some(statement);
                        storage = alias;
                    }
                    // A string key has no index path below it: a dynamic
                    // level that more dynamic levels follow counts the
                    // element it selects through an alias of it.
                    Some(nested @ IrContainerElement::Container { .. })
                        if key.is_some()
                            && (depth + 1..vars.len()).any(|below| {
                                vars[below].is_some()
                                    && !matches!(dimensions.get(below), Some(Some(_)))
                            }) =>
                    {
                        if steps.called_selection && levels.is_empty() {
                            return Err(format!(
                                "`foreach` over an element of `{name}` in `{}` calls a subroutine in a selection below a string key; assign the element to a variable first",
                                self.path
                            ));
                        }
                        let (alias, statement) = self.bind_nested_element(
                            storage,
                            std::mem::take(&mut indices),
                            key.take(),
                            &nested,
                        )?;
                        bind = Some(statement);
                        storage = alias;
                        selected = 0;
                    }
                    Some(IrContainerElement::Container { .. }) => {}
                    _ => {
                        return Err(format!(
                            "`foreach` over `{name}` in `{}` names a dimension its element does not have",
                            self.path
                        ))
                    }
                }
            }
            let keyed = (selected == 0 || bind.is_some())
                .then(|| self.cg.model.containers[storage].kind.clone())
                .filter(|kind| matches!(kind, IrContainerKind::Associative { .. }));
            // A called selection is evaluated again at each bound test and
            // key step of every level (decision S12-D1).
            let rebinds = if steps.called_selection {
                chain.extend(bind.take());
                chain.clone()
            } else {
                Vec::new()
            };
            if let Some(kind) = keyed {
                if kind
                    == (IrContainerKind::Associative {
                        key: IrAssocKey::Wildcard,
                    })
                {
                    return Err(format!(
                        "`foreach` over wildcard associative array `{name}` in `{}` has no legal key iterator",
                        self.path
                    ));
                }
                let storage_key = self.foreach_key_storage(*variable, &kind, &mut declarations)?;
                match &storage_key {
                    AssocKeyStorage::Integral(local, ..) => indices.push(foreach_local_read(local)),
                    AssocKeyStorage::Class(_, read) => indices.push(class_key_expr(read.clone())),
                    AssocKeyStorage::StringObject(object) => {
                        key = Some(IrStringExpr::Read(*object))
                    }
                    AssocKeyStorage::StringLocal(local) => {
                        key = Some(IrStringExpr::LocalRead(local.clone()))
                    }
                }
                levels.push(Level::Keyed {
                    storage,
                    key: storage_key,
                    bind,
                    rebinds,
                    first: format!("_fe_first_{}_{depth}", h.0),
                });
                continue;
            }
            let local = self.foreach_integral_local(*variable)?;
            declarations.push(self.foreach_local_decl(*variable, &local));
            let size = match (&key, selected) {
                (None, 0) => IrContainerExpr::Size(storage),
                (None, _) => IrContainerExpr::NestedSize {
                    container: storage,
                    indices: indices.clone(),
                },
                (Some(key), 1) => IrContainerExpr::NestedSizeString {
                    container: storage,
                    key: key.clone(),
                },
                (Some(_), _) => {
                    return Err(format!(
                        "`foreach` over `{name}` in `{}` selects below a string key and a queue or dynamic array; assign the element to a variable first",
                        self.path
                    ))
                }
            };
            indices.push(IrExpr::resize_to(foreach_local_read(&local), 32, true));
            levels.push(Level::Counted {
                local,
                size,
                bind,
                rebinds,
            });
        }
        if levels.is_empty() {
            return Ok(Vec::new());
        }
        let (mut nested, brk) = self.lower_loop_body(body)?;
        for level in levels.into_iter().rev() {
            match level {
                Level::Counted {
                    local,
                    size,
                    bind,
                    rebinds,
                } => {
                    let read = || foreach_local_read(&local);
                    let size = IrExpr::new(IrExprKind::Container(Box::new(size)), 32, true, None);
                    let mut init = vec![IrStmt::Assign {
                        lhs: foreach_local_lhs(&local),
                        rhs: IrExpr::resize_to(loop_index_expr(0), local.width, local.signed),
                        nba: false,
                    }];
                    // The aliases bound for a bound test are released with
                    // it: the test only keeps the size.
                    let (before, size) = if rebinds.is_empty() {
                        (steps.refresh.clone(), size)
                    } else {
                        let bound = ProcLocalInfo {
                            c_name: format!("{}_bound", local.c_name),
                            width: 32,
                            signed: true,
                            two_state: true,
                            static_signal: None,
                        };
                        init.insert(
                            0,
                            IrStmt::DeclLocal {
                                name: bound.c_name.clone(),
                                width: 32,
                                signed: true,
                                two_state: true,
                                init: None,
                            },
                        );
                        let mut test = steps.refresh.clone();
                        test.extend(rebinds);
                        test.push(IrStmt::Assign {
                            lhs: foreach_local_lhs(&bound),
                            rhs: size,
                            nba: false,
                        });
                        (vec![IrStmt::Block(test)], foreach_local_read(&bound))
                    };
                    nested = vec![IrStmt::For {
                        init,
                        cond: sequenced(&before, common_bin_expr(IrBinOp::Lt, read(), size)),
                        incr: vec![IrStmt::Assign {
                            lhs: foreach_local_lhs(&local),
                            rhs: IrExpr::resize_to(
                                common_bin_expr(IrBinOp::Add, read(), loop_index_expr(1)),
                                local.width,
                                local.signed,
                            ),
                            nba: false,
                        }],
                        body: nested,
                    }];
                    if let Some(bind) = bind {
                        nested = vec![IrStmt::Block(vec![bind, nested.remove(0)])];
                    }
                }
                Level::Fixed(local, left, right, shared) => {
                    nested = self.fixed_foreach_loop(&local, left, right, shared, nested);
                }
                Level::Keyed {
                    storage,
                    key,
                    bind,
                    rebinds,
                    first,
                } => {
                    let mut step = steps.refresh.clone();
                    step.extend(rebinds);
                    let mut statements: Vec<IrStmt> = bind.into_iter().collect();
                    statements.extend(self.keyed_foreach_loop(storage, &key, first, nested, step));
                    nested = vec![IrStmt::Block(statements)];
                }
            }
        }
        declarations.extend(nested);
        declarations.extend(brk);
        Ok(vec![IrStmt::Block(declarations)])
    }

    /// An alias of the container of type `nested` held in the element of
    /// `storage` that `indices` (or string `key`) select, and the statement
    /// binding it.
    fn bind_nested_element(
        &mut self,
        storage: usize,
        indices: Vec<IrExpr>,
        key: Option<IrStringExpr>,
        nested: &IrContainerElement,
    ) -> Result<(usize, IrStmt), String> {
        let root = IrChandleExpr::ContainerElement {
            container: storage,
            indices,
            key: key.map(Box::new),
            write: false,
        };
        self.bind_located_container(root, nested)
    }

    /// An alias of the container of type `nested` that `root` locates, and
    /// the statement binding it.
    fn bind_located_container(
        &mut self,
        root: IrChandleExpr,
        nested: &IrContainerElement,
    ) -> Result<(usize, IrStmt), String> {
        let (Some(kind), IrContainerElement::Container { element, .. }) =
            (nested.nested_kind(), nested)
        else {
            return Err("a nested element alias binds a container element".to_owned());
        };
        let alias = self.cg.model.containers.len();
        self.cg.model.containers.push(IrContainer {
            c_name: format!("S_llg_container_{alias}"),
            element: (**element).clone(),
            kind,
            initial_size: None,
            activation: true,
            class_field: None,
            receiver: None,
        });
        let bind = IrStmt::Container(Box::new(IrContainerStmt::BindElement {
            root: crate::sim::ir::IrValueItemRoot::Element(root),
            items: Vec::new(),
            container: alias,
            live: false,
        }));
        Ok((alias, bind))
    }

    /// The declaration of the integral iterator `variable` of a `foreach`.
    /// A loop variable belongs to the loop, not to an iteration (SV 12.7.3),
    /// so a `join_none`/`join_any` branch nested in the loop that names it
    /// shares the loop's one cell (a shared frame cell) and sees the value
    /// the loop leaves (see `foreach_fork_shared`).
    fn foreach_local_decl(&mut self, variable: NodeId, info: &ProcLocalInfo) -> IrStmt {
        let (name, width, signed, two_state) =
            (info.c_name.clone(), info.width, info.signed, info.two_state);
        let init = default_real_local_initializer(width);
        if self.cg.foreach_fork_shared(variable) {
            self.cg.shared_locals.insert(variable);
            return IrStmt::SharedLocal {
                name,
                width,
                signed,
                two_state,
                init,
            };
        }
        IrStmt::DeclLocal {
            name,
            width,
            signed,
            two_state,
            init,
        }
    }

    fn foreach_integral_local(&mut self, variable: NodeId) -> Result<ProcLocalInfo, String> {
        let local = self.cg.collect_loop_var(&self.path, variable)?;
        if local.width == 0 {
            return Err(format!(
                "`foreach` iterator `{}` in `{}` must be an integral key",
                self.cg.node(variable).name,
                self.path
            ));
        }
        Ok(local)
    }

    /// One fixed foreach dimension from `left` to `right` around `body`.
    /// The loop leaves its iterator at `right` unless a fork branch shares
    /// it (`shared`): then it steps once more, past `right`, as the loop of
    /// 12.7.3 does whose test fails after the last index.
    fn fixed_foreach_loop(
        &mut self,
        local: &ProcLocalInfo,
        left: i32,
        right: i32,
        shared: bool,
        mut body: Vec<IrStmt>,
    ) -> Vec<IrStmt> {
        let read = || foreach_local_read(local);
        let init = IrStmt::Assign {
            lhs: foreach_local_lhs(local),
            rhs: IrExpr::resize_to(loop_index_expr(left), local.width, local.signed),
            nba: false,
        };
        let increasing = left <= right;
        let done = self.new_label("fe");
        let at_endpoint = common_bin_expr(IrBinOp::Eq, read(), loop_index_expr(right));
        let next = common_bin_expr(
            if increasing {
                IrBinOp::Add
            } else {
                IrBinOp::Sub
            },
            read(),
            loop_index_expr(1),
        );
        let incr = IrStmt::Assign {
            lhs: foreach_local_lhs(local),
            rhs: IrExpr::resize_to(next, local.width, local.signed),
            nba: false,
        };
        let mut leave = Vec::with_capacity(2);
        if shared {
            leave.push(incr.clone());
        }
        leave.push(IrStmt::Goto(done.clone()));
        body.push(IrStmt::If {
            cond: at_endpoint,
            then_: leave,
            els: None,
            check: IrUniquePriorityCheck::None,
        });
        body.push(incr);
        vec![
            IrStmt::Block(vec![init, IrStmt::Forever { body }]),
            IrStmt::Label(done),
        ]
    }

    /// The key iterator of an associative traversal; a local it needs goes
    /// to `declarations`.
    fn foreach_key_storage(
        &mut self,
        variable: NodeId,
        kind: &IrContainerKind,
        declarations: &mut Vec<IrStmt>,
    ) -> Result<AssocKeyStorage, String> {
        Ok(match kind {
            IrContainerKind::Associative {
                key:
                    IrAssocKey::Integral {
                        width,
                        signed,
                        two_state,
                    },
            } => {
                let local = self.foreach_integral_local(variable)?;
                declarations.push(self.foreach_local_decl(variable, &local));
                AssocKeyStorage::Integral(local, *width, *signed, *two_state)
            }
            IrContainerKind::Associative {
                key: IrAssocKey::Handle { .. },
            } => {
                // The iterator is a handle variable of the block, or of the
                // subroutine whose locals include it.
                if self.func.is_none() {
                    self.cg
                        .collect_block_native(&self.path.clone(), variable, variable)?;
                }
                declarations.extend(self.lower_variable_decl(variable)?);
                let (target, read) = self.cg.lower_chandle_lvalue(&self.path, variable)?;
                AssocKeyStorage::Class(target, read)
            }
            IrContainerKind::Associative {
                key: IrAssocKey::String,
            } => {
                if let Some(object) = self.cg.object_of(&self.path, variable) {
                    if self.cg.model.objects[object].ty != crate::sim::ir::IrObjectType::String {
                        return Err(format!(
                            "`foreach` iterator `{}` in `{}` is not a string key",
                            self.cg.node(variable).name,
                            self.path
                        ));
                    }
                    AssocKeyStorage::StringObject(object)
                } else {
                    let name = if let Some(name) =
                        self.cg.proc_string_local_name(variable).map(str::to_owned)
                    {
                        name
                    } else {
                        let name = self.cg.collect_loop_string_var(&self.path, variable)?;
                        // A fork branch shares the loop's one key (SV 12.7.3).
                        declarations.push(if self.cg.foreach_fork_shared(variable) {
                            self.cg.shared_locals.insert(variable);
                            IrStmt::SharedString {
                                name: name.clone(),
                                init: None,
                                observed: self.cg.native_observed(variable, self.inst),
                            }
                        } else {
                            IrStmt::DeclString {
                                name: name.clone(),
                                init: None,
                            }
                        });
                        name
                    };
                    AssocKeyStorage::StringLocal(name)
                }
            }
            _ => {
                return Err(format!(
                    "`foreach` key iterator in `{}` needs an associative array",
                    self.path
                ))
            }
        })
    }

    /// Walk the keys of `container` in order around `source_body`. The
    /// traversal expressions update the iterator in place and return whether
    /// a key was found; the first/next choice is guarded by a one-bit local
    /// `first_name` so first is called once and mutations made by the body
    /// are observed by next.
    fn keyed_foreach_loop(
        &mut self,
        container: usize,
        key_storage: &AssocKeyStorage,
        first_name: String,
        source_body: Vec<IrStmt>,
        step: Vec<IrStmt>,
    ) -> Vec<IrStmt> {
        let first_info = ProcLocalInfo {
            c_name: first_name.clone(),
            width: 1,
            signed: false,
            two_state: true,
            static_signal: None,
        };
        let tag = first_name.clone();
        let mut statements = vec![IrStmt::DeclLocal {
            name: first_name,
            width: 1,
            signed: false,
            two_state: true,
            init: Some(Box::new(loop_index_expr(1))),
        }];
        let traverse = |direction: IrAssocTraversal| {
            let operation = match key_storage {
                AssocKeyStorage::Class(target, read) => {
                    return class_key_traversal(
                        container,
                        direction,
                        read.clone(),
                        target.clone(),
                        format!("{tag}_{direction:?}"),
                    )
                }
                AssocKeyStorage::Integral(local, key_width, key_signed, key_two_state) => {
                    IrContainerExpr::AssocTraverse {
                        container,
                        direction,
                        key_address: format!("&{}", local.c_name),
                        key_signal: None,
                        key_width: *key_width,
                        key_signed: *key_signed,
                        key_two_state: *key_two_state,
                    }
                }
                AssocKeyStorage::StringObject(key_object) => IrContainerExpr::AssocTraverseString {
                    container,
                    direction,
                    key_object: *key_object,
                },
                AssocKeyStorage::StringLocal(key_name) => {
                    IrContainerExpr::AssocTraverseStringLocal {
                        container,
                        direction,
                        key_name: key_name.clone(),
                    }
                }
            };
            IrExpr::new(IrExprKind::Container(Box::new(operation)), 32, true, None)
        };
        let done = self.new_label("fe");
        let first_read = IrExpr::new(
            IrExprKind::LocalRead(first_info.c_name.clone()),
            first_info.width,
            first_info.signed,
            None,
        );
        let clear_first = IrStmt::Assign {
            lhs: IrLhs::WholeRef {
                addr: format!("&{}", first_info.c_name),
                width: first_info.width,
                signed: first_info.signed,
                two_state: first_info.two_state,
                shortreal: false,
            },
            rhs: loop_index_expr(0),
            nba: false,
        };
        let stop_if_missing = |condition: IrExpr| IrStmt::If {
            cond: condition,
            then_: Vec::new(),
            els: Some(vec![IrStmt::Goto(done.clone())]),
            check: IrUniquePriorityCheck::None,
        };
        let select_next = stop_if_missing(traverse(IrAssocTraversal::Next));
        let select_first = stop_if_missing(traverse(IrAssocTraversal::First));
        let select = IrStmt::If {
            cond: first_read,
            then_: vec![clear_first, select_first],
            els: Some(vec![select_next]),
            check: IrUniquePriorityCheck::None,
        };
        // What each step evaluates again runs before its key selection, in a
        // block of its own: an alias it binds is released with the step.
        let mut body = step;
        let stepped = !body.is_empty();
        body.push(select);
        body.extend(source_body);
        if stepped {
            body = vec![IrStmt::Block(body)];
        }
        statements.push(IrStmt::Forever { body });
        statements.push(IrStmt::Label(done));
        statements
    }

    pub(super) fn lower_foreach(&mut self, h: NodeId) -> Result<Vec<IrStmt>, String> {
        // A queue or dynamic-array member of a container record element is
        // iterated over a copy made when the loop starts. The copy is the
        // loop's array only: the body names the element again and stages
        // its own copies.
        let array_declared = match self.cg.kind(h) {
            NodeKind::Stmt(StmtKind::Foreach {
                array: Some(array), ..
            }) => self.cg.container_globals.contains_key(array),
            _ => true,
        };
        let expressions = self
            .cg
            .node(h)
            .children
            .iter()
            .copied()
            .filter(|child| matches!(self.cg.kind(*child), NodeKind::Expr(_)))
            .collect::<Vec<_>>();
        // `foreach (aa["k"][j])`: the frontend's array is the variable, and
        // the selected element is the loop's array; `sqq["a"][1]` selects
        // below such an element, `af[k][1]` a member of a fixed element, and
        // `v[5][1][0]` a container inside that member.
        let named_element = |expression: NodeId| {
            self.cg.is_nested_element(expression)
                || self.cg.is_element_member_container(expression)
                || self.cg.selects_below_string_element(expression)
        };
        let below_level = |expression: NodeId| {
            !named_element(expression) && self.cg.selects_below_staged_level(expression)
        };
        // Such a selection that calls a subroutine would bind its levels once
        // for the whole loop, where each key step evaluates it again
        // (decision S12-D1).
        if let Some(called) = expressions
            .iter()
            .find(|expression| below_level(**expression) && !self.cg.side_effect_free(**expression))
        {
            return Err(self.cg.locate_error(
                *called,
                format!(
                    "`foreach` over a container selected by a call inside a container level of an element in `{}` is not supported; assign the selection to a variable first",
                    self.path
                ),
            ));
        }
        let nested_element = expressions
            .iter()
            .any(|expression| named_element(*expression) || below_level(*expression));
        // A selection that calls a subroutine is evaluated again at each
        // bound test and key step (decision S12-D1), so it binds no alias
        // for the whole loop.
        let called_selection = expressions.iter().any(|expression| {
            !self.cg.side_effect_free(*expression)
                && (self.cg.container_element_path(*expression).is_some()
                    || self.cg.associative_string_element(*expression).is_some())
        });
        if (!array_declared || nested_element) && !called_selection {
            for expression in expressions {
                if let Some((mut before, _)) =
                    self.cg.stage_expression_members(&self.path, expression)?
                {
                    let staged = self
                        .cg
                        .staged_element_member(expression)
                        .or_else(|| self.cg.staged_nested_element(expression))
                        .map(|staged| (staged, Vec::new()))
                        // `sqq["a"][1]`: the container below the bound element.
                        .or_else(|| self.cg.select_below_staged_element(expression));
                    self.cg.end_element_member_staging();
                    if let Some((staged, prefix)) = staged {
                        before.extend(self.lower_foreach_loops(
                            h,
                            Some((ContainerInfo { ir: staged }, prefix)),
                        )?);
                        return Ok(vec![IrStmt::Block(before)]);
                    }
                }
            }
        }
        self.lower_foreach_loops(h, None)
    }

    /// The select of a container element that is the array of `foreach`
    /// `h` (`aq[5]` of `foreach (aq[5][i])`), unless the array was already
    /// bound (`staged`) or names a class property through a handle.
    fn foreach_element_select(&self, h: NodeId, staged: bool) -> Option<NodeId> {
        if staged {
            return None;
        }
        self.cg.node(h).children.iter().copied().find(|child| {
            matches!(
                self.cg.kind(*child),
                NodeKind::Expr(ExprKind::ArraySelect { .. } | ExprKind::BitSelect { .. })
            )
        })
    }

    /// The container and indices of a flattened select that crosses an
    /// associative level (`aaq[1][4]` of `int aaq[int][int][$]`), which has
    /// no direct element path: the loop binds the nested array instead.
    fn flat_element_path(&self, node: NodeId) -> Option<(usize, Vec<NodeId>)> {
        let NodeKind::Expr(ExprKind::ArraySelect { base, indices }) = self.cg.kind(node) else {
            return None;
        };
        let container = self.cg.container_of_select(node, *base)?.ir;
        let string_key = matches!(
            self.cg.model.containers[container].kind,
            IrContainerKind::Associative {
                key: IrAssocKey::String
            }
        );
        (!string_key && !self.cg.is_fixed_view(container)).then(|| (container, indices.clone()))
    }

    /// `foreach (s[i])` over a string visits each byte index (SV 6.16: a
    /// string is an ordered collection of characters).
    fn lower_string_foreach(
        &mut self,
        h: NodeId,
        array: NodeId,
        string_element: bool,
        vars: &[Option<NodeId>],
        body: NodeId,
    ) -> Result<Option<Vec<IrStmt>>, String> {
        let is_string = string_element
            || matches!(
                self.cg.kind(array),
                NodeKind::Var { ty } | NodeKind::FuncArg { ty, .. } if ty.kind == "string"
            );
        let ([Some(variable)], true) = (vars, is_string) else {
            return Ok(None);
        };
        let source = self
            .cg
            .node(h)
            .children
            .iter()
            .copied()
            .find(|child| matches!(self.cg.kind(*child), NodeKind::Expr(_)))
            .unwrap_or(array);
        let value = self.cg.lower_string(&self.path, source)?;
        let local = self.cg.collect_loop_var(&self.path, *variable)?;
        // Declared before the body, whose fork branches look up the sharing.
        let declaration = self.foreach_local_decl(*variable, &local);
        let (source_body, brk) = self.lower_loop_body(body)?;
        let read = || {
            IrExpr::new(
                IrExprKind::LocalRead(local.c_name.clone()),
                local.width,
                local.signed,
                None,
            )
        };
        let lhs = || IrLhs::WholeRef {
            addr: format!("&{}", local.c_name),
            width: local.width,
            signed: local.signed,
            two_state: local.two_state,
            shortreal: false,
        };
        let length = crate::sim::codegen::lowering::objects::object_query(
            crate::sim::ir::IrObjectQuery::StringLen(value),
            32,
            true,
        );
        let mut statements = vec![
            declaration,
            IrStmt::For {
                init: vec![IrStmt::Assign {
                    lhs: lhs(),
                    rhs: IrExpr::resize_to(loop_index_expr(0), local.width, local.signed),
                    nba: false,
                }],
                cond: common_bin_expr(IrBinOp::Lt, read(), length),
                incr: vec![IrStmt::Assign {
                    lhs: lhs(),
                    rhs: IrExpr::resize_to(
                        common_bin_expr(IrBinOp::Add, read(), loop_index_expr(1)),
                        local.width,
                        local.signed,
                    ),
                    nba: false,
                }],
                body: source_body,
            },
        ];
        statements.extend(brk);
        Ok(Some(vec![IrStmt::Block(statements)]))
    }

    fn lower_foreach_loops(
        &mut self,
        h: NodeId,
        staged: Option<(ContainerInfo, Vec<NodeId>)>,
    ) -> Result<Vec<IrStmt>, String> {
        let (array, vars, dimensions, body) = match self.cg.kind(h) {
            NodeKind::Stmt(StmtKind::Foreach {
                array,
                vars,
                dimensions,
                body,
            }) => (*array, vars.clone(), dimensions.clone(), *body),
            _ => unreachable!("non-foreach passed to lower_foreach"),
        };
        let array = array.ok_or_else(|| {
            format!(
                "cannot resolve the array iterated by `foreach` in `{}`",
                self.path
            )
        })?;
        let mut declarations = Vec::new();

        // A zero-length foreach list is explicitly a no-op in SystemVerilog;
        // it is useful for generated code and must not accidentally execute
        // the body once.  The owned DB retains the list length, including
        // trailing omitted dimensions, so this check is unambiguous.
        if vars.is_empty() {
            return Ok(Vec::new());
        }

        // The owned statement retains the complete source-slot dimensions,
        // including packed element dimensions and omitted slots. Storage arrays
        // only retain unpacked coordinates and cannot supply this information.
        let fixed_dimensions = dimensions.iter().copied().collect::<Option<Vec<_>>>();
        if let Some(dimensions) = fixed_dimensions {
            // An omitted iterator does not synthesize a loop. If every source
            // slot is omitted, there are no traversed dimensions and the body
            // must not run.
            if vars.iter().all(Option::is_none) {
                return Ok(Vec::new());
            }

            let mut locals = Vec::with_capacity(vars.len());
            for variable in &vars {
                let Some(variable) = *variable else {
                    locals.push(None);
                    continue;
                };
                let info = self.cg.collect_loop_var(&self.path, variable)?;
                if info.width == 0 {
                    return Err(format!(
                        "`foreach` iterator `{}` in `{}` must be an integral index",
                        self.cg.node(variable).name,
                        self.path
                    ));
                }
                declarations.push(self.foreach_local_decl(variable, &info));
                let shared = self.cg.shared_locals.contains(&variable);
                locals.push(Some((info, shared)));
            }

            let (source_body, brk) = self.lower_loop_body(body)?;
            let mut nested = source_body;
            for (local, (left, right)) in locals.iter().zip(dimensions.iter()).rev() {
                // An omitted dimension is not traversed and does not consume
                // or synthesize an iterator local.
                if let Some((local, shared)) = local {
                    nested = self.fixed_foreach_loop(local, *left, *right, *shared, nested);
                }
            }
            nested.extend(brk);
            declarations.extend(nested);
            return Ok(vec![IrStmt::Block(declarations)]);
        }

        // `foreach (h.a[i])` reads the array of the object `h` names.
        let paths: Vec<NodeId> = self
            .cg
            .node(h)
            .children
            .iter()
            .copied()
            .filter(|child| {
                matches!(
                    self.cg.kind(*child),
                    NodeKind::Expr(ExprKind::HierPath { .. } | ExprKind::MemberSelect { .. })
                )
            })
            .collect();
        let selected = paths.iter().find_map(|child| self.cg.container_of(*child));
        // The computed handles of the array, evaluated at each bound check
        // and key step (decision S12-D1).
        let mut handles = Vec::new();
        for path in paths {
            if let Some(before) = self.cg.enter_receiver_root(path) {
                self.cg.leave_receiver_root(path, &before);
                handles.extend(before);
            }
        }
        let staged_or_selected = staged.is_some() || selected.is_some();
        let (staged, staged_prefix) = staged.unzip();
        let staged_prefix = staged_prefix.unwrap_or_default();
        let Some(container) = staged
            .or(selected)
            .or_else(|| self.cg.container_globals.get(&array).cloned())
            .or_else(|| self.cg.container_of_select(h, array))
        else {
            if let Some(statements) = self.lower_string_foreach(h, array, false, &vars, body)? {
                return Ok(statements);
            }
            if let Some(error) = self
                .cg
                .node(h)
                .children
                .iter()
                .find_map(|child| self.cg.record_result_member_error(*child, &self.path))
            {
                return Err(error);
            }
            return Err(format!(
                "`foreach` target `{}` in `{}` is not a supported fixed array or container",
                self.cg.node(array).name,
                self.path
            ));
        };
        // A traversal other than an indexed one-dimensional one declares
        // the handles before the loop and assigns them at each step; that
        // one declares them in its condition.
        let (handle_declarations, refresh) = refreshed_handles(handles.clone())?;
        let mut steps = StepEvaluation {
            refresh,
            called_selection: false,
        };
        if !staged_prefix.is_empty() {
            let mut statements = handle_declarations;
            statements.extend(self.lower_nested_container_foreach(
                h,
                array,
                (container.ir, staged_prefix),
                &vars,
                &dimensions,
                body,
                &steps,
            )?);
            return Ok(vec![IrStmt::Block(statements)]);
        }
        // `foreach (aq[5][i])` iterates the nested element the select names,
        // not the variable the frontend resolves the array to (SV 12.7.3).
        if let Some(element) = self.foreach_element_select(h, staged_or_selected) {
            let path = self
                .cg
                .container_element_path(element)
                .or_else(|| self.flat_element_path(element))
                .or_else(|| {
                    self.cg
                        .associative_string_element(element)
                        .map(|(container, key)| (container, vec![key]))
                });
            let element_type = path
                .as_ref()
                .and_then(|(root, indices)| self.cg.container_element_type(*root, indices.len()));
            if element_type == Some(IrContainerElement::String) {
                if let Some(statements) = self.lower_string_foreach(h, array, true, &vars, body)? {
                    return Ok(statements);
                }
            }
            // An element that is a fixed array of containers is walked from
            // its fixed levels (`foreach (af[3][j, i])`).
            let element_type = element_type.filter(|element| match element {
                IrContainerElement::Container { .. } => true,
                IrContainerElement::FixedArray { element, .. } => {
                    matches!(**element, IrContainerElement::Container { .. })
                }
                _ => false,
            });
            let (Some((root, selection)), Some(_)) = (path, element_type) else {
                return Err(format!(
                    "`foreach` over an element of `{}` in `{}` is not supported for this element; assign the element to a variable first",
                    self.cg.node(array).name,
                    self.path
                ));
            };
            // The selection is evaluated at every bound test and key step
            // (decision S12-D1), so one that calls binds at each step.
            steps.called_selection = !selection
                .iter()
                .all(|index| self.cg.side_effect_free(*index));
            let mut statements = handle_declarations;
            statements.extend(self.lower_nested_container_foreach(
                h,
                array,
                (root, selection),
                &vars,
                &dimensions,
                body,
                &steps,
            )?);
            return Ok(vec![IrStmt::Block(statements)]);
        }
        if vars.len() > 1 {
            let mut statements = handle_declarations;
            statements.extend(self.lower_nested_container_foreach(
                h,
                array,
                (container.ir, Vec::new()),
                &vars,
                &dimensions,
                body,
                &steps,
            )?);
            return Ok(vec![IrStmt::Block(statements)]);
        }
        if vars.len() != 1 {
            return Err(format!(
                "`foreach` over resizable container `{}` in `{}` supports one dimension",
                self.cg.node(array).name,
                self.path
            ));
        }
        let Some(variable) = vars[0] else {
            // The one supplied dimension is omitted, so the loop has no
            // traversed dimension and its body is not executed.
            return Ok(Vec::new());
        };
        let kind = self.cg.model.containers[container.ir].kind.clone();
        let is_associative = matches!(&kind, IrContainerKind::Associative { .. });
        if is_associative
            && matches!(
                &kind,
                IrContainerKind::Associative {
                    key: IrAssocKey::Wildcard
                }
            )
        {
            return Err(format!(
                "`foreach` over wildcard associative array `{}` in `{}` has no legal key iterator",
                self.cg.node(array).name,
                self.path
            ));
        }
        if !is_associative {
            let local = self.cg.collect_loop_var(&self.path, variable)?;
            if local.width == 0 {
                return Err(format!(
                    "`foreach` iterator `{}` in `{}` must be an integral key",
                    self.cg.node(variable).name,
                    self.path
                ));
            }
            declarations.push(self.foreach_local_decl(variable, &local));
            let (source_body, brk) = self.lower_loop_body(body)?;
            let read = || foreach_local_read(&local);
            if !matches!(
                &kind,
                IrContainerKind::Dynamic | IrContainerKind::Queue { .. }
            ) {
                return Err(format!(
                    "`foreach` target `{}` in `{}` has an unsupported container kind",
                    self.cg.node(array).name,
                    self.path
                ));
            }
            let size = IrExpr::new(
                IrExprKind::Container(Box::new(IrContainerExpr::Size(container.ir))),
                32,
                true,
                None,
            );
            let mut cond = common_bin_expr(IrBinOp::Lt, read(), size);
            if !handles.is_empty() {
                let (width, signed) = (cond.width, cond.signed);
                cond = IrExpr::new(
                    IrExprKind::Sequence(Box::new(crate::sim::ir::IrSequenceExpr {
                        statements: handles,
                        value: cond,
                    })),
                    width,
                    signed,
                    None,
                );
            }
            let next = common_bin_expr(IrBinOp::Add, read(), loop_index_expr(1));
            let init = IrStmt::Assign {
                lhs: foreach_local_lhs(&local),
                rhs: IrExpr::resize_to(loop_index_expr(0), local.width, local.signed),
                nba: false,
            };
            let incr = IrStmt::Assign {
                lhs: foreach_local_lhs(&local),
                rhs: IrExpr::resize_to(next, local.width, local.signed),
                nba: false,
            };
            declarations.push(IrStmt::For {
                init: vec![init],
                cond,
                incr: vec![incr],
                body: source_body,
            });
            declarations.extend(brk);
            return Ok(vec![IrStmt::Block(declarations)]);
        }

        declarations.extend(handle_declarations);
        if let IrContainerKind::Associative { .. } = kind {
            let key_storage = self.foreach_key_storage(variable, &kind, &mut declarations)?;
            let (source_body, brk) = self.lower_loop_body(body)?;
            declarations.extend(self.keyed_foreach_loop(
                container.ir,
                &key_storage,
                format!("_fe_first_{}", h.0),
                source_body,
                steps.refresh,
            ));
            declarations.extend(brk);
            return Ok(vec![IrStmt::Block(declarations)]);
        }
        Err(format!(
            "`foreach` target `{}` in `{}` has an unsupported container kind",
            self.cg.node(array).name,
            self.path
        ))
    }
}
