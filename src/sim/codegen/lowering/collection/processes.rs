//! Processes.

use super::super::containers::PatternAssignmentKind;
use super::nets::AliasTarget;
use super::writer_index::WriterIndex;
use super::*;
use crate::sim::codegen::error::located;
use crate::IdSet;

#[cfg(test)]
mod tests;

/// Per-site state while publishing positional-pattern continuous leaves.
struct PatternContinuousRemap<'l> {
    /// Leaf target nodes in emitted assignment order.
    leaves: &'l [NodeId],
    next_leaf: usize,
    captures: usize,
    /// Activation-local fixed arrays (oversized source snapshots).
    local_arrays: HashSet<usize>,
    /// Next contribution terminal per resolved group. Pattern leaves are
    /// separate electrical contributions; sharing one slot would make a
    /// later selected leaf erase an earlier one.
    terminals: HashMap<usize, usize>,
    /// The site's transition delay: each leaf is its own delayed driver.
    delay: Option<IrInertialDelay>,
    /// Instance path for diagnostics and hidden delayed-driver processes.
    path: &'l str,
}

/// Whether a lowered pattern statement only writes locals or activation
/// arrays (`locals`), as source capture and construction do.
fn pattern_statement_is_local(statement: &IrStmt, locals: &HashSet<usize>) -> bool {
    let all = |statements: &[IrStmt]| {
        statements
            .iter()
            .all(|statement| pattern_statement_is_local(statement, locals))
    };
    match statement.unlocated() {
        IrStmt::DeclLocal { .. } => true,
        IrStmt::Assign {
            lhs: IrLhs::WholeRef { .. },
            ..
        } => true,
        IrStmt::Assign {
            lhs: IrLhs::ArrayElem { arr, .. },
            ..
        } => locals.contains(arr),
        IrStmt::FixedArrayFill { array, .. } => locals.contains(array),
        IrStmt::FixedValueAssign { dst, .. } => locals.contains(&dst.array),
        IrStmt::FixedArrayCopy { dst, .. } => locals.contains(dst),
        IrStmt::Block(statements) => !statements.is_empty() && all(statements),
        IrStmt::For {
            init, incr, body, ..
        } => all(init) && all(incr) && all(body),
        _ => false,
    }
}

impl PatternContinuousRemap<'_> {
    fn next_terminal(&mut self, group: usize) -> usize {
        let terminal = self.terminals.entry(group).or_default();
        let current = *terminal;
        *terminal += 1;
        current
    }
}

impl<'a> Codegen<'a> {
    /// Find lexical `.name` declarations used by primitive conditional
    /// patterns in one procedural body. Slang keeps the pattern declaration
    /// on the pattern node rather than as a statement child, so the normal
    /// declaration walk cannot allocate its automatic storage before the
    /// predicate is lowered. Walk both structural children and the owned
    /// semantic references embedded in statements and expressions; the
    /// visited set keeps function and declaration references from looping.
    pub(in super::super) fn conditional_pattern_targets(&self, root: NodeId) -> Vec<NodeId> {
        // The walk follows references out of `root`, through the bodies of
        // its callees, so a design without such variables must not start it.
        if !self.db.has_conditional_pattern_bindings() {
            return Vec::new();
        }
        let mut pending = vec![root];
        let mut visited = IdSet::new();
        let mut targets = Vec::new();
        let mut target_set = HashSet::new();
        while let Some(node) = pending.pop() {
            if !visited.insert(node) {
                continue;
            }
            let predicate = match self.kind(node) {
                NodeKind::Stmt(StmtKind::IfElse { predicate, .. })
                | NodeKind::Expr(ExprKind::Conditional { predicate, .. }) => Some(predicate),
                _ => None,
            };
            if let Some(predicate) = predicate {
                for clause in &predicate.clauses {
                    let Some(pattern) = clause.pattern else {
                        continue;
                    };
                    self.collect_conditional_pattern_targets(
                        pattern,
                        &mut visited,
                        &mut target_set,
                        &mut targets,
                    );
                }
            }
            if let NodeKind::Stmt(StmtKind::PatternCase { items, .. }) = self.kind(node) {
                for item in items {
                    self.collect_conditional_pattern_targets(
                        item.pattern,
                        &mut visited,
                        &mut target_set,
                        &mut targets,
                    );
                }
            }
            pending.extend(self.node(node).children.iter().copied());
            let mut references = Vec::new();
            self.kind(node).append_references(&mut references);
            pending.extend(references);
        }
        targets
    }

    fn collect_conditional_pattern_targets(
        &self,
        pattern: NodeId,
        visited: &mut IdSet<NodeId>,
        target_set: &mut HashSet<NodeId>,
        targets: &mut Vec<NodeId>,
    ) {
        if !visited.insert(pattern) {
            return;
        }
        let Some(info) = self.db.conditional_pattern(pattern) else {
            return;
        };
        if info.kind == crate::core::db::ConditionalPatternKind::Binding {
            if let Some(target) = info.binding {
                if target_set.insert(target) {
                    targets.push(target);
                }
            }
        }
        for field in self
            .db
            .conditional_pattern_fields(pattern)
            .into_iter()
            .flatten()
        {
            self.collect_conditional_pattern_targets(field.pattern, visited, target_set, targets);
        }
        if let Some(payload) = info.value_pattern {
            self.collect_conditional_pattern_targets(payload, visited, target_set, targets);
        }
    }

    pub(in super::super) fn emit_pass(&mut self, top: NodeId, pass: Pass) -> Result<(), String> {
        let path = self.scope_path_of(top);
        self.emit_pass_inst(top, &path, pass)
    }

    fn emit_pass_inst(&mut self, inst: NodeId, path: &str, pass: Pass) -> Result<(), String> {
        match pass {
            Pass::Comb => {
                for c in &self.node(inst).children {
                    match self.kind(*c) {
                        NodeKind::ContAssign { .. } => self.emit_cont_assign(inst, path, *c)?,
                        NodeKind::Gate { .. } => self.emit_gate(inst, path, *c)?,
                        _ => {}
                    }
                }
                for c in &self.node(inst).children {
                    match self.kind(*c) {
                        NodeKind::GenScope => self.emit_gen_scope(inst, *c, Pass::Comb)?,
                        NodeKind::GenScopeArray => {
                            for gs in self.node(*c).children.clone() {
                                if matches!(self.kind(gs), NodeKind::GenScope) {
                                    self.emit_gen_scope(inst, gs, Pass::Comb)?;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                for c in &self.node(inst).children {
                    if matches!(self.kind(*c), NodeKind::ModuleInst { .. }) {
                        let child_path = self.scope_path_of(*c);
                        self.emit_pass_inst(*c, &child_path, Pass::Comb)?;
                    }
                }
            }
            Pass::Links => {
                for c in &self.node(inst).children {
                    match self.kind(*c) {
                        NodeKind::GenScope => self.emit_gen_scope(inst, *c, Pass::Links)?,
                        NodeKind::GenScopeArray => {
                            for gs in self.node(*c).children.clone() {
                                if matches!(self.kind(gs), NodeKind::GenScope) {
                                    self.emit_gen_scope(inst, gs, Pass::Links)?;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                for c in &self.node(inst).children {
                    if matches!(self.kind(*c), NodeKind::ModuleInst { .. }) {
                        let child_path = self.scope_path_of(*c);
                        self.emit_links(path, *c)?;
                        self.emit_pass_inst(*c, &child_path, Pass::Links)?;
                    }
                }
            }
            Pass::Procs => {
                // A procedural checker's instantiation statement queues its
                // static assertions instead (17.3.1).
                let queued = self.queued_by_procedural_checker(inst);
                for c in &self.node(inst).children {
                    if !queued
                        && matches!(
                            self.kind(*c),
                            NodeKind::Stmt(StmtKind::ConcurrentAssertion { .. })
                        )
                    {
                        self.emit_concurrent_assertion(inst, path, *c)?;
                    }
                }
                for c in &self.node(inst).children {
                    if matches!(self.kind(*c), NodeKind::Process { .. }) {
                        self.emit_process(inst, path, *c)?;
                    }
                }
                // Processes inside generate scopes are emitted exactly like
                // instance processes (mirroring the Comb pass's gen-scope
                // walk); genvar references inline to the gen-scope parameter
                // values collected by `collect_gen_scope`.
                for c in &self.node(inst).children {
                    match self.kind(*c) {
                        NodeKind::GenScope => self.emit_gen_scope(inst, *c, Pass::Procs)?,
                        NodeKind::GenScopeArray => {
                            for gs in self.node(*c).children.clone() {
                                if matches!(self.kind(gs), NodeKind::GenScope) {
                                    self.emit_gen_scope(inst, gs, Pass::Procs)?;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                for c in &self.node(inst).children {
                    if matches!(self.kind(*c), NodeKind::ModuleInst { .. }) {
                        let child_path = self.scope_path_of(*c);
                        self.emit_pass_inst(*c, &child_path, Pass::Procs)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Emit one elaborated generate scope, recursively preserving its concrete
    /// hierarchy path for nested scopes and generated instances.
    fn emit_gen_scope(&mut self, inst: NodeId, gs: NodeId, pass: Pass) -> Result<(), String> {
        let gs_path = self.scope_path_of(gs);
        for child in self.node(gs).children.clone() {
            match self.kind(child) {
                NodeKind::ContAssign { .. } if pass == Pass::Comb => {
                    self.emit_cont_assign(inst, &gs_path, child)?
                }
                NodeKind::Gate { .. } if pass == Pass::Comb => {
                    self.emit_gate(inst, &gs_path, child)?
                }
                NodeKind::Process { .. } if pass == Pass::Procs => {
                    self.emit_process(inst, &gs_path, child)?
                }
                NodeKind::Stmt(StmtKind::ConcurrentAssertion { .. })
                    if pass == Pass::Procs && !self.queued_by_procedural_checker(inst) =>
                {
                    self.emit_concurrent_assertion(inst, &gs_path, child)?
                }
                NodeKind::GenScope => self.emit_gen_scope(inst, child, pass)?,
                NodeKind::GenScopeArray => {
                    for nested in self.node(child).children.clone() {
                        if matches!(self.kind(nested), NodeKind::GenScope) {
                            self.emit_gen_scope(inst, nested, pass)?;
                        }
                    }
                }
                NodeKind::ModuleInst { .. } => {
                    let child_path = self.scope_path_of(child);
                    if pass == Pass::Links {
                        self.emit_links(&gs_path, child)?;
                    }
                    self.emit_pass_inst(child, &child_path, pass)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    // ── Continuous assignments ─────────────────────────────────────────────

    /// A continuous assignment to a string variable or a record with string
    /// or chandle leaves (SV 10.3.2). It has no packed driver value, so it
    /// is a process that performs the owned procedural write at time zero
    /// and again whenever an RHS dependency, including a string's content
    /// marker, changes.
    fn emit_native_cont_assign(
        &mut self,
        path: &str,
        ca: NodeId,
        lhs: NodeId,
        rhs: NodeId,
    ) -> Result<(), String> {
        if matches!(self.kind(ca), NodeKind::ContAssign { delay: Some(_), .. }) {
            return Err(format!(
                "delayed continuous assignment to string or native record storage in `{path}` is not supported"
            ));
        }
        // SV 6.14 forbids chandles in continuous assignments; a record
        // member is assigned by the record's continuous assignment too.
        let chandle_leaf = self
            .resolve_unpacked_aggregate(lhs)
            .is_some_and(|selection| {
                selection.storage.leaves.iter().any(|leaf| {
                    leaf.path.starts_with(&selection.prefix)
                        && leaf.object.is_some_and(|object| {
                            self.model.objects[self.reference_object(object)].ty
                                == IrObjectType::Chandle
                        })
                })
            });
        if chandle_leaf {
            return Err(format!(
                "continuous assignment of a record with a chandle member in `{path}` is illegal (SV 6.14)"
            ));
        }
        let statement = if self.is_string_expr(path, lhs) {
            self.lower_object_assignment(path, lhs, rhs, true, Operation::Assignment)?
        } else {
            self.lower_unpacked_aggregate_assignment(path, lhs, rhs, false, Operation::Assignment)?
        }
        .ok_or_else(|| {
            format!("continuous assignment in `{path}` has no string or native record target")
        })?;
        let fn_name = self.new_fn_name(path, "ca");
        let sigs = self.continuous_assignment_reads(path, lhs, rhs)?;
        let body = self.wrap_continuous_self_feedback(ca, lhs, &sigs, vec![statement])?;
        let shape = if sigs.is_empty() {
            IrShape::RunOnce
        } else {
            IrShape::SensLoop { reads: sigs }
        };
        let origin = self.origin(ca);
        self.model.processes.push(
            IrProcess::new_with_origin(
                fn_name,
                format!("{}.assign", self.source_path(path)),
                shape,
                Vec::new(),
                body,
                origin,
            )
            .into_continuous_assignment(),
        );
        Ok(())
    }

    /// Emit one continuous assignment. In a program it is sensitive to its
    /// operands like any continuous assignment but is scheduled in the
    /// Reactive region (IEEE 1800-2009 24.3.1), so the processes it lowers to
    /// carry the program instance; they are not program initials and never
    /// extend the program's lifetime.
    fn emit_cont_assign(&mut self, inst: NodeId, path: &str, ca: NodeId) -> Result<(), String> {
        let first = self.model.processes.len();
        let continuous = std::mem::replace(&mut self.continuous_lowering, true);
        let lowered = self.emit_cont_assign_driver(inst, path, ca);
        self.continuous_lowering = continuous;
        lowered?;
        if self.db.is_program_instance(inst) {
            for process in &mut self.model.processes[first..] {
                process.set_program(Some(inst.0));
            }
        }
        Ok(())
    }

    fn emit_cont_assign_driver(
        &mut self,
        inst: NodeId,
        path: &str,
        ca: NodeId,
    ) -> Result<(), String> {
        self.emit_cont_assign_driver_unlocated(inst, path, ca)
            .map_err(|error| self.locate_error(ca, error))
    }

    /// [`Self::emit_cont_assign_driver`] before its failure is located.
    fn emit_cont_assign_driver_unlocated(
        &mut self,
        inst: NodeId,
        path: &str,
        ca: NodeId,
    ) -> Result<(), String> {
        let node = self.node(ca);
        if let NodeKind::ContAssign { net_decl: true, .. } = self.kind(ca) {
            // Array and variable declaration initializers are applied in
            // `main()` at collection time. True-net declarations continue
            // below and use the ordinary event-driven continuous-assignment
            // path, including RunOnce for a constant RHS.
            if self.cont_assign_array_target(ca).is_some() || self.scalar_init_ca.contains(&ca) {
                return Ok(());
            }
            match self.net_decl_target(ca) {
                NetDeclTarget::TrueNet => {}
                NetDeclTarget::UnsupportedNet(net_type) => {
                    return Err(format!(
                        "net declaration assignment in `{path}` targets unsupported net type \
                         {net_type:?} (trireg and biased/resolved net classes outside the \
                         standalone subset are not supported)"
                    ));
                }
                NetDeclTarget::Array | NetDeclTarget::Variable | NetDeclTarget::Unknown => {
                    return Err(format!(
                        "declaration initializer (`net = value` at declaration) in `{path}` \
                         is not supported"
                    ));
                }
            }
        }
        let lhs = node
            .children
            .first()
            .copied()
            .ok_or_else(|| format!("continuous assignment without LHS in `{path}`"))?;
        let rhs = node
            .children
            .get(1)
            .copied()
            .ok_or_else(|| format!("continuous assignment without RHS in `{path}`"))?;
        // Callee resolution in the RHS and elaborated alias bounds needs the
        // owning instance.
        self.inst = inst;
        let alias_target = self.continuous_alias_target(ca, lhs)?;
        let plain_target = alias_target == AliasTarget::Plain;
        let has_structural_driver = self.has_structural_driver(ca);
        if has_structural_driver && !self.net_lvalue_selects_are_constant(lhs) {
            return Err(format!(
                "continuous assignment to a resolved net in `{path}` requires constant select \
                 indices and bounds; dynamic or unpacked-array-dependent selectors are not \
                 supported"
            ));
        }
        // Driver evaluation must keep watching its inputs while a captured
        // propagation event is pending (IEEE 1364-2001 6.1.3). A net
        // declaration assignment's delay is this driver's delay, not a net
        // delay (the frontend capture gives it only to the assignment).
        let scaled_delay = match self.kind(ca) {
            NodeKind::ContAssign {
                delay: Some(de), ..
            } => Some(self.driver_delay(path, ca, *de).map_err(|error| {
                self.locate_error(
                    ca,
                    format!("continuous assignment delay in `{path}`: {error}"),
                )
            })?),
            _ => None,
        };
        if let Some(mut pattern_body) = self.lower_p30_pattern_lvalue_assignment(
            path,
            lhs,
            rhs,
            PatternAssignmentKind::Continuous,
            Operation::Assignment,
        )? {
            // Continuous targets are static (IEEE 1800-2009 Table 10-1): a
            // runtime leaf selector would need retargeting, not a fixed driver.
            if !self.net_lvalue_selects_are_constant(lhs) {
                return Err(format!(
                    "continuous assignment-pattern LHS in `{path}` requires constant select indices"
                ));
            }
            // Remap even without a registered site so a resolved target that
            // site discovery missed fails closed instead of bypassing its net.
            let leaves = self.positional_pattern_lvalue_targets(path, lhs)?;
            let mut remap = PatternContinuousRemap {
                leaves: &leaves,
                next_leaf: 0,
                captures: 0,
                local_arrays: HashSet::new(),
                terminals: HashMap::new(),
                delay: scaled_delay.clone(),
                path,
            };
            self.remap_pattern_continuous_targets(&mut pattern_body, ca, &mut remap)?;
            if remap.next_leaf != leaves.len() {
                return Err(format!(
                    "continuous assignment-pattern lowering in `{path}` lost a target leaf"
                ));
            }
            let fn_name = self.new_fn_name(path, "ca");
            self.reject_process_status_wait(path, rhs)?;
            let sigs = self.collect_read_signals(path, rhs)?;
            // Delayed leaves publish in a later event, like any delayed driver.
            let body = if scaled_delay.is_none() {
                self.wrap_continuous_self_feedback(ca, lhs, &sigs, vec![pattern_body])?
            } else {
                vec![pattern_body]
            };
            let shape = if sigs.is_empty() {
                IrShape::RunOnce
            } else {
                IrShape::SensLoop { reads: sigs }
            };
            let origin = self.origin(ca);
            self.model.processes.push(
                IrProcess::new_with_origin(
                    fn_name,
                    format!("{}.assign", self.source_path(path)),
                    shape,
                    Vec::new(),
                    body,
                    origin,
                )
                .into_continuous_assignment(),
            );
            return Ok(());
        }
        // A zero-delay continuous driver of descriptor-backed variable storage
        // (the whole array or a constant row) uses the procedural fixed-array
        // owner, like a descriptor port link; flattening it would generate
        // code proportional to the logical extent.
        let descriptor_target = !has_structural_driver
            && plain_target
            && matches!(self.kind(ca), NodeKind::ContAssign { delay: None, .. })
            && self.lhs_is_variable_storage(lhs)
            && self
                .array_net_target_parts(lhs)
                .is_some_and(|(array, indices)| {
                    indices.len() < array.dims.len() && self.model.arrays[array.ir].sparse()
                });
        if descriptor_target {
            if let Some(statement) =
                self.lower_p30_fixed_array_assignment(path, lhs, rhs, true, Operation::Assignment)?
            {
                let fn_name = self.new_fn_name(path, "ca");
                let sigs = self.continuous_assignment_reads(path, lhs, rhs)?;
                let body = self.wrap_continuous_self_feedback(ca, lhs, &sigs, vec![statement])?;
                let shape = if sigs.is_empty() {
                    IrShape::RunOnce
                } else {
                    IrShape::SensLoop { reads: sigs }
                };
                let origin = self.origin(ca);
                self.model.processes.push(
                    IrProcess::new_with_origin(
                        fn_name,
                        format!("{}.assign", self.source_path(path)),
                        shape,
                        Vec::new(),
                        body,
                        origin,
                    )
                    .into_continuous_assignment(),
                );
                return Ok(());
            }
        }
        if !has_structural_driver
            && plain_target
            && (self.is_string_expr(path, lhs)
                || self.native_record_target(lhs)
                || self.column_record_storage(lhs).is_some())
        {
            // Column-layout records have no packed driver value either; the
            // process copies them column by column.
            return self.emit_native_cont_assign(path, ca, lhs, rhs);
        }
        let mut lh = self.lower_lhs(path, lhs)?;
        if has_structural_driver {
            if let Some(group) = self.unmapped_structural_group(&lh, ca) {
                return Err(self.locate_error(
                    ca,
                    format!(
                        "{} has no structural driver mapping for resolved net group {}",
                        self.driver_site_label(ca),
                        group
                    ),
                ));
            }
            lh = self.remap_continuous_targets(lh, ca)?;
        }
        let rhs_ir = self.lower_expr(path, rhs)?;
        let rhs_ir = apply_lhs_assignment_context(&self.model, &lh, rhs_ir);
        let body = if let AliasTarget::Mixed(operands) = &alias_target {
            self.mixed_continuous_drivers(path, ca, &lh, operands, rhs_ir, scaled_delay.clone())?
        } else if let AliasTarget::Alias(bindings) = alias_target {
            let rhs_name = format!("_alias_rhs_{}", ca.index());
            let rhs_value = IrExpr::new(
                IrExprKind::LocalRead(rhs_name.clone()),
                rhs_ir.width(),
                rhs_ir.signed(),
                None,
            );
            let assignments = self.alias_driver_assignments(ca, &bindings, &rhs_value, |_| 0)?;
            self.publish_alias_drivers(
                path,
                ca,
                rhs_name,
                rhs_ir,
                assignments,
                scaled_delay.clone(),
            )?
        } else if let Some(delay) = scaled_delay.clone() {
            self.initialize_delayed_lhs(&lh)?;
            if matches!(lh, IrLhs::Stream { .. }) {
                // A concatenation is one vector target (6.1.3): one delay
                // from the whole value, then every part at once.
                vec![
                    self.delayed_shadow_driver(path, ca, rhs_ir, delay, |shadow| {
                        vec![IrStmt::Assign {
                            lhs: lh,
                            rhs: shadow,
                            nba: false,
                        }]
                    })?,
                ]
            } else {
                vec![IrStmt::InertialAssign {
                    lhs: lh,
                    rhs: rhs_ir,
                    delay,
                }]
            }
        } else {
            vec![IrStmt::Assign {
                lhs: lh,
                rhs: rhs_ir,
                nba: false,
            }]
        };
        let fn_name = self.new_fn_name(path, "ca");
        let sigs = self.continuous_assignment_reads(path, lhs, rhs)?;
        // A delayed driver publishes in a later event, after its wait is
        // armed, so only zero-delay drivers need the self-feedback loop.
        let body = if scaled_delay.is_none() {
            self.wrap_continuous_self_feedback(ca, lhs, &sigs, body)?
        } else {
            body
        };
        let shape = if sigs.is_empty() {
            // Constant driver: evaluate once at t=0, then end (the value can
            // never change, so there is nothing to wait on).
            IrShape::RunOnce
        } else {
            IrShape::SensLoop { reads: sigs }
        };
        let origin = self.origin(ca);
        self.model.processes.push(
            IrProcess::new_with_origin(
                fn_name,
                format!("{}.assign", self.source_path(path)),
                shape,
                Vec::new(),
                body,
                origin,
            )
            .into_continuous_assignment(),
        );
        Ok(())
    }

    /// Statements that drive alias or net-array driver slots with `value`,
    /// captured once in the local `name` that `assignments` read. A delayed
    /// site touching one slot gives that slot an inertial driver; a site
    /// split over several slots is one delayed vector driver
    /// ([`Self::delayed_shadow_driver`]), so the alias split neither
    /// changes the delay choice nor applies the delay twice.
    pub(super) fn publish_alias_drivers(
        &mut self,
        path: &str,
        source: NodeId,
        name: String,
        value: IrExpr,
        assignments: Vec<(IrLhs, IrExpr)>,
        delay: Option<IrInertialDelay>,
    ) -> Result<Vec<IrStmt>, String> {
        let capture = |init: IrExpr| IrStmt::DeclLocal {
            name: name.clone(),
            width: init.width(),
            signed: init.signed(),
            init: Some(Box::new(init)),
            two_state: false,
        };
        // One assignment reads the value once: it selects from the value
        // itself, so an evaluation declares no local (a narrow contribution
        // to a shared group then costs what the copy's whole write did).
        if let [(lhs, rhs)] = assignments.as_slice() {
            if let Some(rhs) = select_from_value(rhs, &name, &value) {
                let lhs = lhs.clone();
                return Ok(vec![match delay {
                    None => IrStmt::Assign {
                        lhs,
                        rhs,
                        nba: false,
                    },
                    Some(delay) => {
                        self.initialize_delayed_lhs(&lhs)?;
                        IrStmt::InertialAssign { lhs, rhs, delay }
                    }
                }]);
            }
        }
        let Some(delay) = delay else {
            let mut body = vec![capture(value)];
            body.extend(assignments.into_iter().map(|(lhs, rhs)| IrStmt::Assign {
                lhs,
                rhs,
                nba: false,
            }));
            return Ok(body);
        };
        // A narrow contribution starts X on its own bits only.
        for (lhs, _) in &assignments {
            self.initialize_delayed_lhs(lhs)?;
        }
        if let [(lhs, rhs)] = assignments.as_slice() {
            return Ok(vec![
                capture(value),
                IrStmt::InertialAssign {
                    lhs: lhs.clone(),
                    rhs: rhs.clone(),
                    delay,
                },
            ]);
        }
        let scheduled = self.delayed_shadow_driver(path, source, value, delay, |shadow| {
            let mut body = vec![capture(shadow)];
            body.extend(assignments.into_iter().map(|(lhs, rhs)| IrStmt::Assign {
                lhs,
                rhs,
                nba: false,
            }));
            body
        })?;
        Ok(vec![scheduled])
    }

    /// The drivers of a continuous assignment whose concatenated target mixes
    /// alias bits with ordinary storage ([`AliasTarget::Mixed`]). The value
    /// is captured once at the target's width; alias operands contribute
    /// through their groups' driver slots and each ordinary operand is
    /// written from its own range of the value through its lowered (and
    /// structurally remapped) part of `lhs`. Every part is written in the
    /// one evaluation, so a delay still applies to the target as one vector
    /// (IEEE 1364-2001 6.1.3, [`Self::publish_alias_drivers`]).
    fn mixed_continuous_drivers(
        &mut self,
        path: &str,
        ca: NodeId,
        lhs: &IrLhs,
        operands: &[AliasTarget],
        rhs: IrExpr,
        delay: Option<IrInertialDelay>,
    ) -> Result<Vec<IrStmt>, String> {
        let IrLhs::Stream { width, .. } = lhs else {
            return Err(self.locate_error(
                ca,
                format!(
                    "{} has a concatenated target that did not lower to its parts",
                    self.driver_site_label(ca)
                ),
            ));
        };
        let width = *width;
        let value = if rhs.width() != width {
            IrExpr::convert_to(rhs.clone(), width, rhs.signed())
        } else {
            rhs
        };
        let name = format!("_alias_rhs_{}", ca.index());
        let captured = IrExpr::new(
            IrExprKind::LocalRead(name.clone()),
            width,
            value.signed(),
            None,
        );
        let mut bindings = Vec::new();
        let mut plain = Vec::new();
        self.split_mixed_target(ca, lhs, operands, 0, &mut bindings, &mut plain)?;
        let mut assignments =
            self.alias_driver_assignments_of_width(ca, &bindings, &captured, width, |_| 0)?;
        for (part, msb, part_width) in plain {
            // `msb` counts from the value's MSB; the select counts from bit 0.
            let right = width - msb - part_width;
            assignments.push((
                part,
                IrExpr::new(
                    IrExprKind::PartSel {
                        base: Box::new(captured.clone()),
                        left: i64::from(right + part_width - 1),
                        right: i64::from(right),
                    },
                    part_width,
                    false,
                    None,
                ),
            ));
        }
        self.publish_alias_drivers(path, ca, name, value, assignments, delay)
    }

    /// Pair the operands of a mixed target with the parts of its lowered
    /// concatenation `lhs`, starting `msb` bits below the value's MSB:
    /// alias bindings are renumbered to whole-value positions and every
    /// ordinary part is returned with its position and width.
    fn split_mixed_target(
        &self,
        ca: NodeId,
        lhs: &IrLhs,
        operands: &[AliasTarget],
        msb: u32,
        bindings: &mut Vec<(IrNetAliasBinding, u32)>,
        plain: &mut Vec<(IrLhs, u32, u32)>,
    ) -> Result<(), String> {
        let parts = match lhs {
            IrLhs::Stream {
                parts,
                slice: 1,
                direction: IrStreamDirection::LeftToRight,
                ..
            } if parts.len() == operands.len() => parts,
            _ => {
                return Err(self.locate_error(
                    ca,
                    format!(
                        "{} has a concatenated target that did not lower to its parts",
                        self.driver_site_label(ca)
                    ),
                ))
            }
        };
        let mut position = msb;
        for ((part, part_width), operand) in parts.iter().zip(operands) {
            match operand {
                AliasTarget::Plain => plain.push((part.clone(), position, *part_width)),
                AliasTarget::Alias(operand_bindings) => bindings.extend(
                    operand_bindings
                        .iter()
                        .map(|(binding, bit)| (binding.clone(), position + bit)),
                ),
                AliasTarget::Mixed(inner) => {
                    self.split_mixed_target(ca, part, inner, position, bindings, plain)?;
                }
            }
            position += part_width;
        }
        Ok(())
    }

    /// Reads that re-evaluate a continuous assignment: the RHS operands and
    /// the runtime selectors of a variable target. A variable_lvalue select
    /// may be non-constant (IEEE 1800-2009 10.3, A.8.5); like a
    /// runtime-selected variable output link (23.3.3.2), a selector change
    /// retargets the write and an unknown selector writes nothing. Net
    /// targets keep constant selects, so they add no reads here.
    fn continuous_assignment_reads(
        &self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
    ) -> Result<Vec<IrDependency>, String> {
        self.reject_process_status_wait(path, rhs)?;
        let mut reads = self.collect_read_signals(path, rhs)?;
        let mut seen = reads.iter().cloned().collect::<HashSet<_>>();
        let mut pending = vec![lhs];
        while let Some(target) = pending.pop() {
            match self.kind(target) {
                NodeKind::Expr(ExprKind::Operation {
                    op: Operation::Concat,
                    operands,
                    ..
                }) => pending.extend(operands.iter().rev().copied()),
                // A member target such as `s[i].lo` keeps its element select
                // among the path references.
                NodeKind::Expr(ExprKind::HierPath { refs, .. }) => pending.extend(
                    refs.iter()
                        .rev()
                        .flatten()
                        .copied()
                        .filter(|reference| matches!(self.kind(*reference), NodeKind::Expr(_))),
                ),
                _ if !self.net_lvalue_selects_are_constant(target) => {
                    self.walk_lhs_select_reads(path, target, &mut seen, &mut reads)?;
                }
                _ => {}
            }
        }
        Ok(reads)
    }

    /// Storage a continuous assignment writes for the single-writer rule.
    /// A variable target whose unpacked selects end in runtime indices
    /// writes its longest static prefix (IEEE 1800-2009 6.5, 11.5.3): the
    /// row named by the leading constant indices, so generated drivers of
    /// disjoint rows stay legal. Other targets use the procedural write set.
    fn add_continuous_lhs_write(&self, lhs: NodeId, writes: &mut HashSet<IrDependency>) {
        if let NodeKind::Expr(ExprKind::Operation {
            op: Operation::Concat,
            operands,
            ..
        }) = self.kind(lhs)
        {
            for operand in operands {
                self.add_continuous_lhs_write(*operand, writes);
            }
            return;
        }
        let row = self
            .array_net_target_parts(lhs)
            .filter(|(array, _)| !array.is_net)
            .and_then(|(array, indices)| {
                let constant = indices
                    .iter()
                    .take_while(|index| self.eval_bound_i128(**index).is_ok())
                    .count();
                if constant == 0 || constant == indices.len() {
                    return None;
                }
                let (first, count) = self.constant_row_cells(&array, &indices[..constant])?;
                self.array_row_write(self.reference_array(array.ir), first, count)
            });
        match row {
            Some(row) => {
                writes.insert(row);
            }
            None => self.add_process_lhs_write(lhs, writes),
        }
    }

    fn remap_pattern_continuous_targets(
        &mut self,
        statement: &mut IrStmt,
        source: NodeId,
        remap: &mut PatternContinuousRemap<'_>,
    ) -> Result<(), String> {
        // Source construction inside activation storage is not a target.
        if pattern_statement_is_local(statement, &remap.local_arrays) {
            return Ok(());
        }
        let dense_loop = dense_row_loop(statement, &self.model);
        match statement.unlocated_mut() {
            IrStmt::Block(statements) => {
                for statement in statements {
                    self.remap_pattern_continuous_targets(statement, source, remap)?;
                }
                Ok(())
            }
            IrStmt::DeclLocal { .. } => Ok(()),
            IrStmt::FixedArrayDeclare(array) => {
                remap.local_arrays.insert(*array);
                Ok(())
            }
            // Oversized variable rows: a descriptor scatter never targets
            // electrical net storage (net arrays are not descriptor-backed).
            IrStmt::FixedValueAssign {
                dst, nba: false, ..
            } if !self.model.arrays[dst.array].is_net() => {
                Self::reject_delayed_descriptor_leaf(remap)?;
                remap.next_leaf += 1;
                Ok(())
            }
            // A dense variable row receives a descriptor row by one copy loop
            // (`dense_row_scatter`); like a descriptor row it is one leaf.
            IrStmt::For { .. } if dense_loop => {
                Self::reject_delayed_descriptor_leaf(remap)?;
                remap.next_leaf += 1;
                Ok(())
            }
            IrStmt::Assign { lhs, rhs, .. } => {
                let leaf = *remap.leaves.get(remap.next_leaf).ok_or_else(|| {
                    "continuous assignment-pattern lowering produced an extra target".to_string()
                })?;
                remap.next_leaf += 1;
                if let Some(bindings) = self.alias_lvalue_bindings(source, leaf)? {
                    // True-net alias views, net-array cells and their constant
                    // selects contribute through canonical group bits. Capture
                    // the leaf value once, then drive each touched group through
                    // this leaf's own contribution slot.
                    let name = format!("_pattern_net_{}_{}", source.index(), remap.captures);
                    remap.captures += 1;
                    let value = IrExpr::new(
                        IrExprKind::LocalRead(name.clone()),
                        rhs.width(),
                        rhs.signed(),
                        None,
                    );
                    let mut groups = bindings
                        .iter()
                        .map(|(binding, _)| binding.group())
                        .collect::<Vec<_>>();
                    groups.sort_unstable();
                    groups.dedup();
                    let mut alias_terminals = HashMap::new();
                    for group in groups {
                        let terminal = remap.next_terminal(group);
                        self.ensure_structural_driver_terminal(source, group, terminal)?;
                        alias_terminals.insert(group, terminal);
                    }
                    let assignments =
                        self.alias_driver_assignments(source, &bindings, &value, |group| {
                            alias_terminals[&group]
                        })?;
                    let block = self.publish_alias_drivers(
                        remap.path,
                        source,
                        name,
                        rhs.clone(),
                        assignments,
                        remap.delay.clone(),
                    )?;
                    *statement = IrStmt::Block(block);
                    return Ok(());
                }
                if self.lhs_selects_net_alias_signal(lhs) {
                    return Err(self.locate_error(
                        source,
                        "continuous assignment-pattern target within a resolved net alias has no electrical bit mapping",
                    ));
                }
                let groups = self.structural_groups_for_lhs(lhs);
                let mut selected_terminals = HashMap::new();
                for group in groups {
                    let terminal = remap.next_terminal(group);
                    self.ensure_structural_driver_terminal(source, group, terminal)?;
                    selected_terminals.insert(group, terminal);
                }
                if let Some(group) =
                    self.unmapped_structural_group_for_terminals(lhs, source, &selected_terminals)
                {
                    return Err(self.locate_error(
                        source,
                        format!(
                            "{} has no structural driver mapping for resolved net group {}",
                            self.driver_site_label(source),
                            group
                        ),
                    ));
                }
                *lhs = self.remap_structural_lhs_for_terminals(
                    lhs.clone(),
                    source,
                    &selected_terminals,
                );
                // Each leaf is its own delayed driver: the pattern targets
                // separate nets, not one vector.
                if let Some(delay) = remap.delay.clone() {
                    self.initialize_delayed_lhs(lhs)?;
                    let target = lhs.clone();
                    let value = rhs.clone();
                    *statement = if matches!(target, IrLhs::Stream { .. }) {
                        self.delayed_shadow_driver(remap.path, source, value, delay, |shadow| {
                            vec![IrStmt::Assign {
                                lhs: target,
                                rhs: shadow,
                                nba: false,
                            }]
                        })?
                    } else {
                        IrStmt::InertialAssign {
                            lhs: target,
                            rhs: value,
                            delay,
                        }
                    };
                }
                Ok(())
            }
            _ => Err(
                "continuous assignment-pattern lowering produced an unsupported target operation"
                    .to_string(),
            ),
        }
    }

    /// A descriptor-backed variable row has no packed driver value, so it
    /// cannot carry a transition delay.
    fn reject_delayed_descriptor_leaf(remap: &PatternContinuousRemap<'_>) -> Result<(), String> {
        if remap.delay.is_some() {
            return Err(format!(
                "delayed continuous assignment-pattern leaf in `{}` targets a descriptor-backed \
                 array row; only packed leaves can carry a transition delay",
                remap.path
            ));
        }
        Ok(())
    }

    fn remap_continuous_targets(&mut self, lhs: IrLhs, source: NodeId) -> Result<IrLhs, String> {
        let IrLhs::Stream {
            parts,
            width,
            slice,
            direction,
        } = lhs
        else {
            return Ok(self.remap_structural_lhs(lhs, source));
        };

        // Each concatenation part is an independent net lvalue. Give parts
        // that land in one resolved group independent contribution slots.
        let mut next_terminal = HashMap::new();
        let mut remapped = Vec::with_capacity(parts.len());
        for (part, part_width) in parts {
            let mut terminals = HashMap::new();
            for group in self.structural_groups_for_lhs(&part) {
                let terminal = *next_terminal.entry(group).or_default();
                next_terminal.insert(group, terminal + 1);
                self.ensure_structural_driver_terminal(source, group, terminal)?;
                terminals.insert(group, terminal);
            }
            remapped.push((
                self.remap_structural_lhs_for_terminals(part, source, &terminals),
                part_width,
            ));
        }
        Ok(IrLhs::Stream {
            parts: remapped,
            width,
            slice,
            direction,
        })
    }

    fn ensure_structural_driver_terminal(
        &mut self,
        source: NodeId,
        group: usize,
        terminal: usize,
    ) -> Result<(), String> {
        if terminal == 0 {
            return Ok(());
        }
        let primary = self
            .structural_driver_signal(source, group)
            .ok_or_else(|| format!("structural driver has no primary slot for group {group}"))?;
        let slot = self.model.signals[primary]
            .net_driver
            .map(|(_, slot)| slot)
            .ok_or_else(|| format!("structural driver signal has no slot for group {group}"))?;
        let strengths = *self.model.net_groups[group]
            .driver_strengths
            .get(slot)
            .ok_or_else(|| {
                format!("structural driver slot {slot} is missing from group {group}")
            })?;
        self.add_structural_driver_for_terminal(group, source, strengths, terminal)?;
        Ok(())
    }

    /// Whether a lowered target selects or streams part of a signal whose
    /// bits are electrical alias bindings rather than ordinary storage.
    fn lhs_selects_net_alias_signal(&self, lhs: &IrLhs) -> bool {
        let aliased = |index: &usize| {
            self.model
                .signals
                .get(*index)
                .is_some_and(|signal| !signal.net_alias.is_empty())
        };
        match lhs {
            IrLhs::PackedSelect { target, .. } | IrLhs::TaggedSelect { target, .. } => {
                self.lhs_selects_net_alias_signal(target)
            }
            IrLhs::Whole(index)
            | IrLhs::Bit(index, ..)
            | IrLhs::Part(index, ..)
            | IrLhs::IdxPart(index, ..) => aliased(index),
            IrLhs::Stream { parts, .. } => parts
                .iter()
                .any(|(part, _)| self.lhs_selects_net_alias_signal(part)),
            IrLhs::WholeRef { .. } | IrLhs::Ref { .. } | IrLhs::ArrayElem { .. } => false,
        }
    }

    /// Net lvalues admit only constant selects. This runs after `self.inst`
    /// is set to the owning instance so elaborated parameters and genvars are
    /// accepted while runtime signal or array-dependent selectors fail.
    pub(super) fn net_lvalue_selects_are_constant(&self, lhs: NodeId) -> bool {
        match self.kind(lhs) {
            NodeKind::Expr(ExprKind::BitSelect { base, index }) => {
                self.net_lvalue_selects_are_constant(*base) && self.eval_bound_i128(*index).is_ok()
            }
            NodeKind::Expr(ExprKind::PartSelect { base, left, right }) => {
                self.net_lvalue_selects_are_constant(*base)
                    && self.eval_bound_i128(*left).is_ok()
                    && self.eval_bound_i128(*right).is_ok()
            }
            NodeKind::Expr(ExprKind::IndexedPartSelect {
                base,
                base_expr,
                width_expr,
                ..
            }) => {
                self.net_lvalue_selects_are_constant(*base)
                    && self.eval_bound_i128(*base_expr).is_ok()
                    && self.eval_bound_i128(*width_expr).is_ok()
            }
            NodeKind::Expr(ExprKind::ArraySelect { base, indices }) => {
                self.net_lvalue_selects_are_constant(*base)
                    && indices
                        .iter()
                        .all(|index| self.eval_bound_i128(*index).is_ok())
            }
            NodeKind::Expr(ExprKind::Cast { operand, .. }) => {
                self.net_lvalue_selects_are_constant(*operand)
            }
            NodeKind::Expr(ExprKind::Operation {
                op: Operation::AssignmentPattern,
                operands,
                ..
            }) => operands.iter().all(|operand| {
                let NodeKind::Expr(ExprKind::Operation {
                    op: Operation::Assignment,
                    operands,
                    ..
                }) = self.kind(*operand)
                else {
                    return false;
                };
                operands
                    .first()
                    .is_some_and(|target| self.net_lvalue_selects_are_constant(*target))
            }),
            _ => true,
        }
    }

    pub(in super::super) fn new_fn_name(&mut self, path: &str, kind: &str) -> String {
        let n = self.proc_seq;
        self.proc_seq += 1;
        format!("p_{}_{}_{}", self.c_path_ident(path), kind, n)
    }

    pub(in super::super) fn new_frame_id(&mut self) -> Result<FrameId, String> {
        let id = FrameId::new(self.frame_seq);
        self.frame_seq = self
            .frame_seq
            .checked_add(1)
            .ok_or_else(|| "activation frame id space exhausted".to_string())?;
        Ok(id)
    }

    /// The implicit `this` of the code being lowered: the enclosing method's
    /// receiver, or, outside any subroutine context, the one a detached fork
    /// branch of a method captured. A subroutine body never inherits a
    /// branch's receiver.
    pub(in super::super) fn method_receiver(&self) -> Option<IrChandleExpr> {
        match &self.func {
            Some(function) => function.class_receiver.clone(),
            None => self.fork_branch_receiver.clone(),
        }
    }

    pub(in super::super) fn capture_binding(&self, node: NodeId) -> Option<&CaptureBinding> {
        self.capture_locals.get(&node)
    }

    // ── Processes ──────────────────────────────────────────────────────────

    /// Enforce the structural restrictions that distinguish a program block
    /// from a module before any of its members are lowered.  The owned DB
    /// carries program identity from Slang, so this check never guesses from
    /// source text or a definition name.  IEEE 1800-2009 24.3 forbids always
    /// procedures, primitives and module/interface/program instances in a
    /// program, including inside its generate constructs (Syntax 24-1 note
    /// 5); continuous assignments and generate scopes are legal members and
    /// execute with program (Reactive) scheduling.
    pub(in super::super) fn validate_program_constructs(&self) -> Result<(), String> {
        for program in self
            .design_nodes()
            .iter()
            .copied()
            .filter(|id| self.db.is_program_instance(*id))
        {
            let path = self.scope_path_of(program);
            let mut pending = self.node(program).children.clone();
            while let Some(child) = pending.pop() {
                let member = match self.kind(child) {
                    // A concurrent assertion item is a legal program member
                    // (A.1.7 `non_port_program_item`); Slang projects it onto
                    // a synthetic `always` whose body holds only assertions.
                    // Slang itself rejects a user-written `always` here.
                    NodeKind::Process {
                        kind: ProcessKind::Always { .. },
                    } if !self.is_assertion_only_process(child) => Some("an always process"),
                    NodeKind::Gate { .. } => Some("a primitive or gate instance"),
                    NodeKind::ModuleInst { .. } | NodeKind::InstanceArray => {
                        Some("a nested module/interface/program instance")
                    }
                    NodeKind::GenScope | NodeKind::GenScopeArray => {
                        pending.extend(self.node(child).children.iter().copied());
                        None
                    }
                    _ => None,
                };
                if let Some(member) = member {
                    return Err(self
                        .locate_error(child, format!("program `{path}` cannot contain {member}")));
                }
            }
        }
        Ok(())
    }

    /// Validate process-family contracts before any process is lowered. These
    /// checks intentionally live in the simulator semantic boundary rather
    /// than in lint: disabling lint must not turn an invalid process into a
    /// generated model with different scheduling semantics.
    pub(in super::super) fn validate_process_semantics(&mut self) -> Result<(), String> {
        let nodes = self.design_nodes();
        let mut declared = super::dependencies::DeclaredStorage::default();
        let process_ids: Vec<NodeId> = nodes
            .iter()
            .copied()
            .filter(|id| matches!(self.kind(*id), NodeKind::Process { .. }))
            .collect();
        let mut writers = Vec::new();
        for process in process_ids {
            let Some(inst) = self.owning_inst(process) else {
                continue;
            };
            self.inst = inst;
            let (always_type, stmt) = match self.kind(process) {
                NodeKind::Process {
                    kind: ProcessKind::Always { always_type },
                } => (
                    Some(*always_type),
                    self.node(process).children.first().copied(),
                ),
                NodeKind::Process {
                    kind: ProcessKind::Initial | ProcessKind::Final,
                } => (None, self.node(process).children.first().copied()),
                _ => (None, None),
            };
            let stmt = stmt.ok_or_else(|| {
                format!(
                    "process `{}` has no executable statement",
                    self.node(process).full_name()
                )
            })?;
            let path = self.scope_path_of(inst);
            self.validate_process_contract(&path, stmt, always_type)?;
            let writes = self.collect_ownership_writes(stmt, &mut declared)?;
            let label = self.process_kind_label(always_type);
            writers.push(ProcessWriter {
                node: process,
                label: format!("{}.{label}", self.source_path(&path)),
                writes,
            });
        }

        // Continuous assignments are independent drivers. Declaration
        // initializers for variables/arrays are initialization, not another
        // process writer; true nets retain their continuous-driver identity.
        // `db.node_ids()` also contains the inactive branch of a conditional
        // generate.  Its declarations remain owned for diagnostics, but they
        // are not executable drivers in this elaborated instance tree.  Walk
        // the active design tree so mutually exclusive generate assignments
        // do not appear as concurrent writers to the same variable.
        for &id in nodes.iter() {
            if !matches!(self.kind(id), NodeKind::ContAssign { .. })
                || !self.is_runtime_continuous_driver(id)
            {
                continue;
            }
            let Some(inst) = self.owning_inst(id) else {
                continue;
            };
            self.inst = inst;
            writers.push(ProcessWriter {
                node: id,
                label: format!("{}.continuous", self.source_path(&self.scope_path_of(inst))),
                writes: self.collect_ownership_writes(id, &mut declared)?,
            });
        }

        // A structural gate is also a driver of its output terminal. Include
        // it so an always-family process cannot silently share that storage.
        // A gate of an untaken generate block does not exist (27.3).
        for id in self.db.instantiated_node_ids() {
            if !matches!(self.kind(id), NodeKind::Gate { .. }) {
                continue;
            }
            let Some(inst) = self.owning_inst(id) else {
                continue;
            };
            self.inst = inst;
            let mut writes = HashSet::new();
            for term in self.gate_driven_terms(id) {
                self.add_process_lhs_write(term, &mut writes);
            }
            if !writes.is_empty() {
                writers.push(ProcessWriter {
                    node: id,
                    label: format!("{}.gate", self.source_path(&self.scope_path_of(inst))),
                    writes,
                });
            }
        }

        // A connected port link is a driver on the side it writes: an input
        // link writes the child storage, an output link writes the parent
        // actual, and an inout link writes both. Treat links as writers here
        // so an always-family process cannot share storage with a port path.
        // A collapsed input port is no driver: its formal is the actual.
        for &id in nodes.iter() {
            if self.port_aliases.contains(&id) {
                continue;
            }
            let (direction, high, low, high_expr) = match self.kind(id) {
                NodeKind::Port {
                    direction,
                    high,
                    low,
                    high_expr,
                    ..
                } => (*direction, *high, *low, *high_expr),
                _ => continue,
            };
            let Some(inst) = self.owning_inst(id) else {
                continue;
            };
            let low = self.port_child_target(id, low);
            let targets = match direction {
                DbDirection::Input => vec![low],
                DbDirection::Output => vec![high_expr.or(high)],
                DbDirection::Inout => vec![low, high_expr.or(high)],
                DbDirection::Mixed
                | DbDirection::None
                | DbDirection::Ref
                | DbDirection::Unsupported => Vec::new(),
            };
            let mut writes = HashSet::new();
            self.inst = inst;
            for target in targets.into_iter().flatten() {
                self.add_process_lhs_write(target, &mut writes);
            }
            if !writes.is_empty() {
                writers.push(ProcessWriter {
                    node: id,
                    label: format!("{}.port", self.source_path(&self.scope_path_of(inst))),
                    writes,
                });
            }
        }

        // A variable continuous assignment has one source-site writer.  The
        // frontend reports this as a warning for some legal-looking forms;
        // allowing code generation would make the result depend on process
        // order, so reject overlapping sites at the owned semantic boundary.
        // Only the left-hand side is the continuous driver. Writes performed
        // inside functions the right-hand side calls are procedural
        // assignments (SV 6.5, 10.3); they conflict with continuous drivers,
        // not with ordinary procedural writers of the same storage.
        let mut continuous_drivers = Vec::new();
        let mut called_writers = Vec::new();
        for writer in &writers {
            // An output port connected to a variable is an implied continuous
            // assignment to that actual (SV 23.3.3.2); its target is the
            // longest static prefix, so a runtime-selected actual drives the
            // whole selected variable.
            if let NodeKind::Port {
                direction: DbDirection::Output,
                high,
                high_expr,
                ..
            } = self.kind(writer.node)
            {
                if let Some(actual) = high_expr
                    .or(*high)
                    .filter(|actual| self.lhs_is_variable_storage(*actual))
                {
                    if let Some(writes) = self.output_port_continuous_writes(actual, &writer.writes)
                    {
                        continuous_drivers.push(ProcessWriter {
                            node: writer.node,
                            label: writer.label.clone(),
                            writes,
                        });
                    }
                }
                continue;
            }
            if !matches!(self.kind(writer.node), NodeKind::ContAssign { .. }) {
                continue;
            }
            let Some(inst) = self.owning_inst(writer.node) else {
                continue;
            };
            self.inst = inst;
            let mut children = self.node(writer.node).children.iter().copied();
            let mut driven = HashSet::new();
            if let Some(lhs) = children.next() {
                self.add_continuous_lhs_write(lhs, &mut driven);
            }
            let mut called = HashSet::new();
            for rhs in children {
                called.extend(self.collect_continuous_conflict_writes(rhs)?);
            }
            if self.continuous_target_is_variable(writer.node) {
                continuous_drivers.push(ProcessWriter {
                    node: writer.node,
                    label: writer.label.clone(),
                    writes: driven,
                });
            }
            if !called.is_empty() {
                called_writers.push(ProcessWriter {
                    node: writer.node,
                    label: format!("{} (called function)", writer.label),
                    writes: called,
                });
            }
        }
        let continuous = continuous_drivers.iter().collect::<Vec<_>>();
        let continuous_index =
            WriterIndex::new(self, continuous.iter().map(|writer| &writer.writes));
        for (index, writer) in continuous.iter().enumerate() {
            for other in continuous_index.overlapping(self, &writer.writes) {
                if other <= index {
                    continue;
                }
                let other = continuous[other];
                if let Some(storage) = self.shared_storage(&writer.writes, &other.writes) {
                    return Err(located(
                        &self.source_location(writer.node),
                        format!(
                            "semantic error: multiple continuous assignments to variable storage `{}` (also written by `{}` at {})",
                            self.dependency_label(storage),
                            other.label,
                            self.source_location(other.node),
                        ),
                    ));
                }
            }
        }

        let mut procedural_writers = Vec::new();
        if !continuous.is_empty() {
            procedural_writers.extend(called_writers);
            for writer in &writers {
                if !matches!(self.kind(writer.node), NodeKind::Process { .. }) {
                    continue;
                }
                let Some(inst) = self.owning_inst(writer.node) else {
                    continue;
                };
                self.inst = inst;
                let statement = self
                    .node(writer.node)
                    .children
                    .first()
                    .copied()
                    .ok_or_else(|| {
                        "procedural writer has no statement at continuous-driver validation"
                            .to_owned()
                    })?;
                procedural_writers.push(ProcessWriter {
                    node: writer.node,
                    label: writer.label.clone(),
                    writes: self.collect_continuous_conflict_writes(statement)?,
                });
            }
            // A declared initializer is also a procedural assignment for this
            // rule. Keep it out of sensitivity writer analysis, but do not let an
            // initialized variable silently acquire another continuous writer.
            for &node in nodes.iter() {
                if !matches!(
                    self.kind(node),
                    NodeKind::Var { .. } | NodeKind::Array { .. }
                ) {
                    continue;
                }
                let Some(initializer) = self.db.var_initializer(node).or_else(|| {
                    self.db
                        .array_meta(node)
                        .filter(|meta| meta.net_type.is_none())
                        .and_then(|meta| meta.init)
                }) else {
                    continue;
                };
                let Some(inst) = self.owning_inst(node) else {
                    continue;
                };
                self.inst = inst;
                let mut writes = self.collect_continuous_conflict_writes(initializer)?;
                self.add_process_lhs_write(node, &mut writes);
                procedural_writers.push(ProcessWriter {
                    node,
                    label: format!(
                        "{}.initializer",
                        self.source_path(&self.scope_path_of(inst))
                    ),
                    writes,
                });
            }
        }
        let procedural_index =
            WriterIndex::new(self, procedural_writers.iter().map(|writer| &writer.writes));
        for driver in &continuous {
            for writer in procedural_index.overlapping(self, &driver.writes) {
                let writer = &procedural_writers[writer];
                if let Some(storage) = self.shared_storage(&driver.writes, &writer.writes) {
                    return Err(located(
                        &self.source_location(driver.node),
                        format!(
                            "semantic error: variable storage `{}` has both a continuous assignment and a procedural assignment by `{}` at {}",
                            self.dependency_label(storage),
                            writer.label,
                            self.source_location(writer.node),
                        ),
                    ));
                }
            }
        }

        // Slang reports a procedural write to a continuously driven static
        // function result as a warning. The result is a variable with one
        // legal continuous driver, so keep the simulator fail-closed when a
        // function body also writes that same result slot.
        for &function in nodes.iter() {
            let NodeKind::FuncTask {
                is_task: false,
                automatic: false,
                ..
            } = self.kind(function)
            else {
                continue;
            };
            let Some(inst) = self.owning_inst(function) else {
                continue;
            };
            self.inst = inst;
            let Some(result) = self
                .node(function)
                .children
                .iter()
                .copied()
                .find(|child| matches!(self.kind(*child), NodeKind::Var { .. }))
            else {
                continue;
            };
            let Some(storage) = self.signal_of(result) else {
                continue;
            };
            let target = self.signal_dependency(storage);
            let Some(driver) = continuous_index
                .overlapping(self, [&target])
                .into_iter()
                .map(|writer| continuous[writer])
                .find(|writer| {
                    writer
                        .writes
                        .iter()
                        .any(|write| self.same_storage(&target, write))
                })
            else {
                continue;
            };
            let Some(body) = self.func_body(function) else {
                continue;
            };
            let writes = self.collect_process_writes(body)?;
            let assigned_return = writes.iter().any(|write| self.same_storage(&target, write))
                || self.function_has_value_return(body)
                || self.function_assigns_return(body, function, result);
            if assigned_return {
                return Err(located(
                    &self.source_location(driver.node),
                    format!(
                        "semantic error: static function result `{}` has both a continuous driver and a procedural write in its body at {}",
                        self.node(function).name,
                        self.source_location(function),
                    ),
                ));
            }
        }

        if !continuous.is_empty() {
            self.validate_called_subroutine_writes(&continuous, &continuous_index)?;
        }

        let writer_index = WriterIndex::new(self, writers.iter().map(|writer| &writer.writes));
        for restricted in writers.iter().filter(|writer| {
            matches!(
                self.kind(writer.node),
                NodeKind::Process {
                    kind: ProcessKind::Always {
                        always_type: AlwaysKind::Comb | AlwaysKind::Latch | AlwaysKind::FlipFlop,
                    },
                }
            )
        }) {
            for other in writer_index.overlapping(self, &restricted.writes) {
                let other = &writers[other];
                if restricted.node == other.node {
                    continue;
                }
                if let Some(storage) = self.shared_storage(&restricted.writes, &other.writes) {
                    return Err(located(
                        &self.source_location(restricted.node),
                        format!(
                            "semantic error: process `{}` has multiple writers for `{}` (also written by `{}` at {})",
                            restricted.label,
                            self.dependency_label(storage),
                            other.label,
                            self.source_location(other.node),
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// The first of `writes` that names the same storage as one of `others`,
    /// in the order of the storage keys.
    fn shared_storage<'w>(
        &self,
        writes: &'w HashSet<IrDependency>,
        others: &HashSet<IrDependency>,
    ) -> Option<&'w IrDependency> {
        writes
            .iter()
            .filter(|write| others.iter().any(|other| self.same_storage(write, other)))
            .min_by_key(|write| self.dependency_sort_key(write))
    }

    fn function_has_value_return(&self, root: NodeId) -> bool {
        if matches!(
            self.kind(root),
            NodeKind::Stmt(StmtKind::Return { value: Some(_) })
        ) {
            return true;
        }
        self.node(root)
            .children
            .iter()
            .any(|child| self.function_has_value_return(*child))
    }

    fn function_assigns_return(&self, root: NodeId, function: NodeId, result: NodeId) -> bool {
        if matches!(self.kind(root), NodeKind::Stmt(StmtKind::Assign { .. }))
            && self
                .node(root)
                .children
                .first()
                .is_some_and(|lhs| self.lhs_targets_function_return(*lhs, function, result))
        {
            return true;
        }
        self.node(root)
            .children
            .iter()
            .any(|child| self.function_assigns_return(*child, function, result))
    }

    fn lhs_targets_function_return(&self, node: NodeId, function: NodeId, result: NodeId) -> bool {
        match self.kind(node) {
            NodeKind::Expr(ExprKind::Ref {
                target: Some(target),
            }) if *target == function || *target == result => true,
            NodeKind::Expr(ExprKind::HierPath { refs, .. })
                if refs.iter().flatten().any(|target| *target == result) =>
            {
                true
            }
            _ => self
                .node(node)
                .children
                .iter()
                .any(|child| self.lhs_targets_function_return(*child, function, result)),
        }
    }

    fn process_kind_label(&self, process_kind: Option<AlwaysKind>) -> &'static str {
        match process_kind {
            Some(AlwaysKind::Comb) => "always_comb",
            Some(AlwaysKind::Latch) => "always_latch",
            Some(AlwaysKind::FlipFlop) => "always_ff",
            Some(AlwaysKind::Always) | Some(AlwaysKind::Unsupported) => "always",
            None => "process",
        }
    }

    // Storage keys also order IR deterministically; source labels are diagnostic-only.
    pub(in super::super) fn dependency_sort_key(&self, dependency: &IrDependency) -> String {
        match dependency {
            IrDependency::Scalar(name) | IrDependency::Real(name) => name.clone(),
            IrDependency::PackedRange {
                storage,
                lsb,
                width,
            } => format!("{}[{lsb} +: {width}]", self.dependency_sort_key(storage)),
            IrDependency::ArrayElement { array, index } => {
                format!("array[{array}] element {index}")
            }
            IrDependency::ArrayContents(array) => format!("array[{array}] contents"),
            IrDependency::ContainerContents(container) => {
                format!("container[{container}] contents")
            }
            IrDependency::ContainerShape(container) => format!("container[{container}] shape"),
            IrDependency::Object(object) => format!("object[{object}] contents"),
            IrDependency::NativeValue(value) => format!("native value[{value}] contents"),
            IrDependency::SharedCell { local, .. } => format!("shared cell {local}"),
            IrDependency::SharedNative { local, .. } => format!("shared native {local}"),
            IrDependency::RefFormal { index, .. } | IrDependency::NativeRefFormal { index, .. } => {
                format!("ref formal {index}")
            }
            IrDependency::NativeAccess(name) => format!("native access {name}"),
        }
    }

    fn is_runtime_continuous_driver(&self, node: NodeId) -> bool {
        match self.kind(node) {
            NodeKind::ContAssign { net_decl: true, .. } => {
                matches!(self.net_decl_target(node), NetDeclTarget::TrueNet)
            }
            NodeKind::ContAssign { .. } => true,
            _ => false,
        }
    }

    fn continuous_target_is_variable(&self, node: NodeId) -> bool {
        let Some(lhs) = self.node(node).children.first().copied() else {
            return false;
        };
        self.lhs_is_variable_storage(lhs)
    }

    fn lhs_is_variable_storage(&self, node: NodeId) -> bool {
        if let Some(expression) = self.modport_expression_target(node) {
            return self.lhs_is_variable_storage(expression);
        }
        if let Some(array) = self.array_of(node) {
            return !array.is_net;
        }
        match self.kind(node) {
            NodeKind::Var { .. } => true,
            NodeKind::Net { .. } => false,
            NodeKind::Expr(ExprKind::Ref {
                target: Some(target),
            }) => self.lhs_is_variable_storage(*target),
            // Member selects of unpacked/packed records and hierarchical
            // references keep their declaration's storage class.
            NodeKind::Expr(ExprKind::HierPath { refs, .. }) => {
                if let Some((root, _)) = self.unpacked_path_for_expr(node) {
                    return root != node && self.lhs_is_variable_storage(root);
                }
                refs.iter()
                    .rev()
                    .flatten()
                    .next()
                    .is_some_and(|target| *target != node && self.lhs_is_variable_storage(*target))
            }
            NodeKind::Expr(
                ExprKind::BitSelect { base, .. }
                | ExprKind::PartSelect { base, .. }
                | ExprKind::IndexedPartSelect { base, .. },
            ) => self.lhs_is_variable_storage(*base),
            NodeKind::Expr(ExprKind::ArraySelect { base, .. }) => {
                self.lhs_is_variable_storage(*base)
            }
            NodeKind::Expr(ExprKind::Cast { operand, .. }) => {
                self.lhs_is_variable_storage(*operand)
            }
            NodeKind::Expr(ExprKind::Operation { operands, .. }) => operands
                .iter()
                .any(|operand| self.lhs_is_variable_storage(*operand)),
            _ => false,
        }
    }

    fn validate_process_contract(
        &self,
        path: &str,
        stmt: NodeId,
        process_kind: Option<AlwaysKind>,
    ) -> Result<(), String> {
        let Some(process_kind) = process_kind else {
            return Ok(());
        };
        let mut scan = ProcessContractScan::default();
        let mut visited = IdSet::new();
        self.scan_process_contract(stmt, &mut scan, &mut visited)?;
        let label = self.process_kind_label(Some(process_kind));
        let path = self.source_path(path);
        if matches!(process_kind, AlwaysKind::Comb | AlwaysKind::Latch)
            && (!scan.event_controls.is_empty()
                || !scan.blocking_timing_controls.is_empty()
                || !scan.fork_controls.is_empty())
        {
            let node = scan
                .event_controls
                .first()
                .or_else(|| scan.blocking_timing_controls.first())
                .or_else(|| scan.fork_controls.first())
                .copied()
                .unwrap_or(stmt);
            return Err(located(
                &self.source_location(node),
                format!(
                    "semantic error: {label} process `{path}` cannot contain a blocking timing control or fork"
                ),
            ));
        }
        if process_kind == AlwaysKind::FlipFlop {
            if scan.event_controls.len() != 1 {
                return Err(format!(
                    "semantic error: always_ff process `{path}` must contain exactly one event control (found {})",
                    scan.event_controls.len()
                ));
            }
            if let Some(node) = scan.blocking_timing_controls.first() {
                return Err(located(
                    &self.source_location(*node),
                    format!("semantic error: always_ff process `{path}` cannot contain a timing control"),
                ));
            }
            if let Some(node) = scan.fork_controls.first() {
                return Err(located(
                    &self.source_location(*node),
                    format!("semantic error: always_ff process `{path}` cannot contain a fork"),
                ));
            }
        }
        Ok(())
    }

    /// A write in a subroutine body is a procedural assignment of the
    /// process that calls it, also where the walk of the process's own
    /// writes does not follow the call: a class method, and what it calls.
    /// A write that [`Self::subroutine_body_writes`] finds in a subroutine
    /// that [`Self::called_subroutines`] reaches, to storage that an output
    /// port or a continuous assignment drives, is an error at the write
    /// (IEEE 1800-2009 23.3.3.2, 6.5; decision A21-D8). Subroutines nothing
    /// calls are not checked, as the industry-standard behaviour does not.
    fn validate_called_subroutine_writes(
        &mut self,
        continuous: &[&ProcessWriter],
        index: &WriterIndex<'_>,
    ) -> Result<(), String> {
        for &(subroutine, body) in self.called_subroutines(None).iter() {
            for (target, writes) in self.subroutine_body_writes(subroutine, body) {
                for driver in index.overlapping(self, &writes) {
                    let driver = continuous[driver];
                    let Some(storage) = self.shared_storage(&writes, &driver.writes) else {
                        continue;
                    };
                    return Err(located(
                        &self.source_location(target),
                        format!(
                            "semantic error: variable storage `{}` has both a continuous assignment by `{}` at {} and a procedural assignment in {}",
                            self.dependency_label(storage),
                            driver.label,
                            self.source_location(driver.node),
                            self.subroutine_label(subroutine),
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Every subroutine, with its body, that a process, a continuous
    /// assignment's right-hand side or a variable initializer of the design
    /// reaches through calls whose callee is known statically (a virtual
    /// method through the class its handle names), each once. Built on first
    /// use from `nodes`, the design's nodes ([`Self::design_nodes`], walked
    /// here when `None`). Only a subroutine with a body is reached, so a
    /// design without one walks none of its processes.
    pub(super) fn called_subroutines(
        &self,
        nodes: Option<&[NodeId]>,
    ) -> std::rc::Rc<[(NodeId, NodeId)]> {
        self.called_subroutines
            .get_or_init(|| {
                let has_body = self
                    .db
                    .nodes()
                    .iter()
                    .any(|node| matches!(node.kind, NodeKind::FuncTask { body: Some(_), .. }));
                match (has_body, nodes) {
                    (false, _) => std::rc::Rc::from([]),
                    (true, Some(nodes)) => self.find_called_subroutines(nodes).into(),
                    (true, None) => self.find_called_subroutines(&self.design_nodes()).into(),
                }
            })
            .clone()
    }

    /// [`Self::called_subroutines`], walked from the processes, continuous
    /// assignments and variable initializers among `nodes`.
    fn find_called_subroutines(&self, nodes: &[NodeId]) -> Vec<(NodeId, NodeId)> {
        let mut pending = Vec::new();
        for node in nodes {
            match self.kind(*node) {
                NodeKind::Process { .. } | NodeKind::ContAssign { .. } => pending.push(*node),
                NodeKind::Var { .. } | NodeKind::Array { .. } => {
                    pending.extend(self.db.var_initializer(*node));
                }
                _ => {}
            }
        }
        let mut called = Vec::new();
        let mut seen = IdSet::new();
        while let Some(node) = pending.pop() {
            if let NodeKind::FuncCall {
                callee: Some(callee),
                ..
            }
            | NodeKind::MethodCall {
                callee: Some(callee),
                ..
            } = self.kind(node)
            {
                let callee = *callee;
                if matches!(self.kind(callee), NodeKind::FuncTask { .. }) && seen.insert(callee) {
                    if let Some(body) = self.func_body(callee) {
                        called.push((callee, body));
                        pending.push(body);
                    }
                }
            }
            pending.extend(self.node(node).children.iter().copied());
        }
        called
    }

    /// The assignment targets in the body of `subroutine` (assignments,
    /// increments, output and inout actuals), each with the storage it
    /// writes. Force, release and deassign are overrides, not competing
    /// assignments (6.5); a `ref` actual writes only through the callee,
    /// whose own body is checked when it is reached; and a target that
    /// names a member through a virtual-interface handle may reach any
    /// instance of its type (A21-D3, A21-D7). Those are left out.
    pub(super) fn subroutine_body_writes(
        &mut self,
        subroutine: NodeId,
        body: NodeId,
    ) -> Vec<(NodeId, HashSet<IrDependency>)> {
        if let Some(inst) = self.owning_inst(subroutine) {
            self.inst = inst;
        }
        let mut found = Vec::new();
        let mut targets = Vec::new();
        let mut handle_paths = Vec::new();
        let mut stack = vec![body];
        while let Some(node) = stack.pop() {
            match self.kind(node) {
                NodeKind::Stmt(
                    StmtKind::Force { .. } | StmtKind::Release { .. } | StmtKind::Deassign { .. },
                ) => continue,
                NodeKind::FuncCall { .. } | NodeKind::MethodCall { .. } => {
                    stack.extend(self.node(node).children.iter().copied());
                    continue;
                }
                _ => {}
            }
            stack.extend(self.node(node).children.iter().copied());
            targets.clear();
            self.written_targets(node, &mut targets);
            for target in &targets {
                handle_paths.clear();
                self.handle_member_writes(*target, &mut handle_paths);
                if !handle_paths.is_empty() {
                    continue;
                }
                let mut writes = HashSet::new();
                self.add_process_lhs_write(*target, &mut writes);
                if !writes.is_empty() {
                    found.push((*target, writes));
                }
            }
        }
        found
    }

    /// `class method `C::m``, `task `t`` or `function `f``.
    fn subroutine_label(&self, subroutine: NodeId) -> String {
        let name = &self.node(subroutine).name;
        if let Some(class) = self
            .node(subroutine)
            .parent
            .filter(|parent| matches!(self.kind(*parent), NodeKind::ClassDef))
        {
            return format!("class method `{}::{name}`", self.node(class).name);
        }
        match self.kind(subroutine) {
            NodeKind::FuncTask { is_task: true, .. } => format!("task `{name}`"),
            _ => format!("function `{name}`"),
        }
    }

    /// Physical `file:line:col` of a node; a `` `line``-mapped position, when
    /// one applies, follows it and never replaces it.
    pub(in super::super) fn source_location(&self, id: NodeId) -> String {
        let node = self.node(id);
        let physical = format!(
            "{}:{}:{}",
            node.file.as_deref().unwrap_or("<unknown>"),
            node.line,
            node.col
        );
        match self.db.logical_position(id) {
            Some(logical) => format!("{physical} (`line {}:{})", logical.file, logical.line),
            None => physical,
        }
    }

    /// `error` located at `node` (`source_location`), unless it already
    /// carries a location from a narrower construct or the node has no
    /// source file (a synthesized node), when an enclosing construct
    /// locates it. The statement and expression lowerings wrap every failure
    /// in this, so a site without a node of its own reports at the innermost
    /// expression or statement that contains it.
    pub(in super::super) fn locate_error(&self, node: NodeId, error: impl Into<String>) -> String {
        let error = error.into();
        if crate::sim::codegen::error::is_located(&error) || self.node(node).file.is_none() {
            error
        } else {
            located(&self.source_location(node), error)
        }
    }

    /// Refuse to follow `node` on a stack that holds no more of them
    /// (`crate::stack`). Syntax alone never gets there.
    pub(in super::super) fn check_stack(&self, node: NodeId) -> Result<(), String> {
        if self.stack_floor.reached() {
            return Err(self.locate_error(node, crate::stack::EXHAUSTED));
        }
        Ok(())
    }

    /// Record lowering warning `message` (CODEGEN-010) located at `node`
    /// as [`locate_error`](Self::locate_error) locates an error.
    pub(in super::super) fn warn_at(&mut self, node: NodeId, message: impl Into<String>) {
        let warning = self.locate_error(node, message);
        self.warnings.push(warning);
    }

    fn scan_process_contract(
        &self,
        node: NodeId,
        scan: &mut ProcessContractScan,
        visited_functions: &mut IdSet<NodeId>,
    ) -> Result<(), String> {
        if self.is_process_self_call(node) {
            return Ok(());
        }
        if self.is_semaphore_constructor_call(node) {
            for child in &self.node(node).children {
                self.scan_process_contract(*child, scan, visited_functions)?;
            }
            return Ok(());
        }
        if self.is_mailbox_constructor_call(node) {
            for child in &self.node(node).children {
                self.scan_process_contract(*child, scan, visited_functions)?;
            }
            return Ok(());
        }
        match self.kind(node) {
            NodeKind::Stmt(StmtKind::EventControl { .. }) => scan.event_controls.push(node),
            NodeKind::Stmt(StmtKind::DelayControl { .. } | StmtKind::CycleDelayControl { .. })
            | NodeKind::Stmt(StmtKind::Wait { .. })
            | NodeKind::Stmt(StmtKind::WaitOrder { .. })
            | NodeKind::Stmt(StmtKind::WaitFork) => {
                scan.blocking_timing_controls.push(node);
            }
            NodeKind::Stmt(StmtKind::Assign {
                blocking: true,
                delay,
                ..
            }) => {
                if delay.is_some() {
                    scan.blocking_timing_controls.push(node);
                }
            }
            NodeKind::Stmt(StmtKind::Fork { join_kind, .. }) => {
                scan.fork_controls.push(node);
                if *join_kind != DbJoinKind::None {
                    scan.blocking_timing_controls.push(node);
                }
            }
            // SV 9.2.2.4 restricts always_ff to one event control and no
            // blocking timing; event triggers and procedural continuous
            // assignments are neither, so they execute like any procedure.
            NodeKind::FuncCall {
                name,
                is_task,
                callee,
                ..
            } => {
                let (function, _) = self.resolve_callee_env(self.inst, name, *is_task, *callee)?;
                if visited_functions.insert(function) {
                    if let Some(body) = self.func_body(function) {
                        self.scan_process_contract(body, scan, visited_functions)?;
                    }
                }
            }
            _ => {}
        }
        for child in &self.node(node).children {
            self.scan_process_contract(*child, scan, visited_functions)?;
        }
        Ok(())
    }

    /// Whether `process` is a procedure whose body holds only concurrent
    /// assertions (other than `expect`) and declarations, with at least one
    /// assertion; `emit_process` lowers such a body as owned assertions.
    fn is_assertion_only_process(&self, process: NodeId) -> bool {
        let Some(stmt) = self.node(process).children.first().copied() else {
            return false;
        };
        let mut assertions = Vec::new();
        self.assertion_only_body(stmt, &mut assertions) && !assertions.is_empty()
    }

    /// Whether the procedure body `stmt` holds only concurrent assertions
    /// (other than `expect`) and declarations; collect them in source order.
    fn assertion_only_body(&self, stmt: NodeId, assertions: &mut Vec<NodeId>) -> bool {
        match self.kind(stmt) {
            NodeKind::Stmt(StmtKind::Begin) => self
                .node(stmt)
                .children
                .iter()
                .all(|child| self.collect_assertion_only_member(*child, assertions)),
            _ => self.collect_assertion_only_member(stmt, assertions),
        }
    }

    /// Whether `node`, a member of a procedure body, holds only concurrent
    /// assertions (other than `expect`) and declarations; push the assertions
    /// onto `assertions` in source order.
    fn collect_assertion_only_member(&self, node: NodeId, assertions: &mut Vec<NodeId>) -> bool {
        match self.kind(node) {
            NodeKind::Stmt(StmtKind::ConcurrentAssertion { kind, .. })
                if *kind != ConcurrentAssertionKind::Expect =>
            {
                assertions.push(node);
                true
            }
            NodeKind::Stmt(StmtKind::Empty) | NodeKind::Var { .. } | NodeKind::FuncArg { .. } => {
                true
            }
            NodeKind::Stmt(StmtKind::Begin) => match self.db.semantic_detail(node) {
                // A scope symbol (a block's or an assertion label's) holds
                // only declarations, including the scopes of named blocks in
                // an assertion's action (`begin : act ... end`); the action
                // statements live in the assertion's own `Block`s.
                Some("StatementBlock") => true,
                // A `begin`-`end` block, its statement list, or the named
                // block a statement label creates around an assertion (16.3).
                Some("Block" | "List") => self
                    .node(node)
                    .children
                    .iter()
                    .all(|child| self.collect_assertion_only_member(*child, assertions)),
                _ => false,
            },
            _ => false,
        }
    }

    /// The concurrent assertions of an assertion member of a module or
    /// checker body: the synthetic `always` process the frontend makes for a
    /// concurrent assertion item, located at the assertion or at the label
    /// block around it. A user-written `always` starts at its keyword.
    pub(in crate::sim::codegen) fn assertion_member_assertions(
        &self,
        proc: NodeId,
    ) -> Option<Vec<NodeId>> {
        let NodeKind::Process {
            kind:
                ProcessKind::Always {
                    always_type: AlwaysKind::Always,
                },
        } = self.kind(proc)
        else {
            return None;
        };
        let body = self.node(proc).children.first().copied()?;
        let (process, statement) = (self.node(proc), self.node(body));
        if (process.line, process.col) != (statement.line, statement.col) {
            return None;
        }
        let mut assertions = Vec::new();
        (self.assertion_only_body(body, &mut assertions) && !assertions.is_empty())
            .then_some(assertions)
    }

    fn emit_process(&mut self, inst: NodeId, path: &str, proc: NodeId) -> Result<(), String> {
        // A procedural checker's instantiation statement queues its static
        // assertions instead (17.3.1).
        if self.queued_by_procedural_checker(inst)
            && self.assertion_member_assertions(proc).is_some()
        {
            return Ok(());
        }
        // Effect collection resolves callees before EmitCtx::new installs its
        // context. Never reuse the previous process's instance for this scan.
        self.inst = inst;
        let (kind, stmt) = match self.kind(proc) {
            NodeKind::Process { kind } => {
                let stmt = self
                    .node(proc)
                    .children
                    .first()
                    .copied()
                    .ok_or_else(|| format!("process without statement in `{path}`"))?;
                (kind, stmt)
            }
            _ => unreachable!("non-process passed to emit_process"),
        };
        let is_initial = matches!(kind, ProcessKind::Initial);
        let is_final = matches!(kind, ProcessKind::Final);
        // Slang represents a module-level assertion member as a synthetic
        // `always` process. Its body is one assertion, not an unbounded
        // user-written `always` loop; use the assertion condition as its
        // implicit trigger set so a constant member runs once and a signal-
        // driven member re-evaluates only when that condition changes.
        let deferred_assertion_member = {
            let at_process = |node: NodeId| {
                self.node(proc).line == self.node(node).line
                    && self.node(proc).col == self.node(node).col
            };
            let is_deferred = |node: NodeId| {
                matches!(
                    self.kind(node),
                    NodeKind::Stmt(StmtKind::ImmediateAssertion { deferred: true, .. })
                )
            };
            // A labeled member is wrapped in a named block at the same
            // location (the label scope).
            (at_process(stmt)
                && (is_deferred(stmt) || self.deferred_assertion_of_label(stmt).is_some()))
            .then_some(stmt)
            .filter(|_| matches!(kind, ProcessKind::Always { .. }))
        };
        let always_type = match kind {
            ProcessKind::Always { always_type } => Some(*always_type),
            ProcessKind::Initial | ProcessKind::Final => None,
        };
        // Slang projects a module-level concurrent assertion onto a synthetic
        // always process whose block carries the assertion statement. It is
        // an owned assertion instance, not an ordinary procedural body; emit
        // it through the sampled assertion path and do not manufacture a
        // process that would try to execute the assertion as a statement.
        // A procedural `expect` is an executable statement that blocks its
        // process (IEEE 1800-2009 16.18), never a projected assertion.
        // A user procedure made only of such assertions is handled the same
        // way, labeled or not and however its blocks nest, so that an
        // `initial` one starts a single attempt below.
        // Any other procedure, including an always_comb or always_latch made
        // only of assertions, queues them as procedural concurrent
        // assertions (16.15.6) through its ordinary body.
        let mut concurrent_assertions = Vec::new();
        let assertion_only_body = matches!(
            kind,
            ProcessKind::Initial
                | ProcessKind::Always {
                    always_type: AlwaysKind::Always
                }
        ) && self.assertion_only_body(stmt, &mut concurrent_assertions)
            && !concurrent_assertions.is_empty();
        if assertion_only_body {
            let first = self.model.assertions.len();
            for assertion in concurrent_assertions {
                self.emit_concurrent_assertion(inst, path, assertion)?;
            }
            // An `initial` procedure runs once, so its procedural assertion
            // queues one instance that matures at time 0 and begins a single
            // attempt at the next leading clock event (16.15.6, F.5.3.1).
            if matches!(kind, ProcessKind::Initial) {
                for assertion in &mut self.model.assertions[first..] {
                    assertion.single_attempt = true;
                }
            }
            return Ok(());
        }
        let ir_kind = match kind {
            ProcessKind::Initial => IrProcessKind::Initial,
            ProcessKind::Final => IrProcessKind::Final,
            ProcessKind::Always {
                always_type: AlwaysKind::Always,
            } => IrProcessKind::Always,
            ProcessKind::Always {
                always_type: AlwaysKind::Comb,
            } => IrProcessKind::Comb,
            ProcessKind::Always {
                always_type: AlwaysKind::Latch,
            } => IrProcessKind::Latch,
            ProcessKind::Always {
                always_type: AlwaysKind::FlipFlop,
            } => IrProcessKind::FlipFlop,
            ProcessKind::Always {
                always_type: AlwaysKind::Unsupported,
            } => IrProcessKind::Always,
        };
        let writes = self.ir_process_writes(self.collect_process_writes(stmt)?);
        let fn_name = self.new_fn_name(path, "proc");
        // Bindings beyond packed capacity get lexical columns where the
        // pattern is tested.
        let pattern_targets = self
            .conditional_pattern_targets(stmt)
            .into_iter()
            .filter(|target| !self.column_binding_target(*target))
            .collect::<Vec<_>>();
        let pattern_decls = pattern_targets
            .into_iter()
            .filter_map(|target| {
                // String pattern variables are process-owned string locals
                // written when their pattern matches (SIM-007).
                if matches!(self.kind(target), NodeKind::Var { ty } if ty.kind == "string") {
                    return Some(Ok(IrStmt::DeclString {
                        name: self.pattern_string_local(target),
                        init: None,
                    }));
                }
                match self.collect_loop_var(path, target) {
                    Ok(info) if info.static_signal.is_none() => Some(Ok(IrStmt::DeclLocal {
                        name: info.c_name,
                        width: info.width,
                        signed: info.signed,
                        two_state: info.two_state,
                        // A real pattern variable (width 0) starts at 0.0.
                        init: (info.width == 0).then(|| Box::new(real_literal_expr(0.0))),
                    })),
                    Ok(_) => None,
                    Err(error) => Some(Err(error)),
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        // 16.15.6: procedural concurrent assertions without a clock of their
        // own take the clock this procedure infers.
        self.procedure_body = Some(stmt);
        // A checker procedure reads its formals' sampled values (17.3) and
        // runs in the Reactive region (17.7.3).
        // A deferred assertion item of a checker is handled as in a module
        // (17.3.1): it runs in the Active region and re-executes when the
        // actuals it reads change, reading their current values (decision
        // A15-D3).
        let checker_procedure =
            self.db.checker_instance(inst).is_some() && deferred_assertion_member.is_none();
        let previous_sampling = std::mem::replace(&mut self.checker_sampling, checker_procedure);
        let lowered = (|| -> Result<_, String> {
            let mut ctx = EmitCtx::new(self, path.to_string(), inst, "0", None, is_final);
            ctx.process_kind = always_type;
            let mut body_stmts = pattern_decls;
            body_stmts.extend(ctx.lower_stmt(stmt)?);
            // Fork-branch coroutines and monitor/strobe evaluators attach to
            // the process (rendered ahead of it).
            let pre_fns = std::mem::take(&mut ctx.pre_fns);
            let plain_always = matches!(
                kind,
                ProcessKind::Always {
                    always_type: AlwaysKind::Always
                }
            );
            let shape = if is_initial || is_final {
                // `initial` and `final` bodies run exactly once (finals after
                // the scheduler exits — the spawn phase is decided below).
                IrShape::RunOnce
            } else if let Some(member) = deferred_assertion_member {
                // SV 16.4.3: the member behaves as if contained in an
                // always_comb procedure, so it re-executes when anything it
                // reads changes, including by-value action arguments.
                let reads = ctx.cg.with_interface_reads(path, member, true, |cg| {
                    cg.collect_process_sensitivity(path, member, Some(AlwaysKind::Comb))
                })?;
                if reads.is_empty() {
                    IrShape::RunOnce
                } else {
                    IrShape::SensLoop { reads }
                }
            } else if !plain_always && !ctx.saw_wait {
                // always_comb/always_latch/always_ff without any event or
                // delay control use the existing sensitivity-driven shape.
                // Run once at t=0, then re-run whenever a read signal changes.
                let mut sigs = ctx.cg.with_interface_reads(
                    path,
                    stmt,
                    always_type != Some(AlwaysKind::Always),
                    |cg| cg.collect_process_sensitivity(path, stmt, always_type),
                )?;
                ctx.cg.add_strength_reads(&mut sigs)?;
                if sigs.is_empty() {
                    let message = format!(
                        "combinational always process in `{}` reads no \
                         signals; evaluating once at time 0",
                        ctx.cg.source_path(path)
                    );
                    ctx.cg.warn_at(proc, message);
                    IrShape::RunOnce
                } else {
                    IrShape::SensLoop { reads: sigs }
                }
            } else {
                IrShape::Loop
            };
            Ok((body_stmts, pre_fns, shape))
        })();
        self.checker_sampling = previous_sampling;
        let (body_stmts, mut pre_fns, shape) = lowered?;
        self.procedure_body = None;
        pre_fns.extend(std::mem::take(&mut self.pending_container_pre_fns));
        let kind_label = if is_initial {
            "initial"
        } else if is_final {
            "final"
        } else {
            self.process_kind_label(always_type)
        };
        let origin = self.origin(proc);
        let mut process = IrProcess::new_with_kind_and_writes(
            fn_name.clone(),
            format!("{}.{kind_label}", self.source_path(path)),
            ir_kind,
            shape,
            writes,
            pre_fns,
            body_stmts,
            origin,
        );
        process.set_program(self.db.is_program_instance(inst).then_some(inst.0));
        process.set_checker(checker_procedure);
        if matches!(ir_kind, IrProcessKind::Always | IrProcessKind::FlipFlop)
            && matches!(process.shape, IrShape::Loop)
            && matches!(
                self.kind(stmt),
                NodeKind::Stmt(StmtKind::EventControl { .. })
            )
        {
            self.armed_procs.insert(fn_name.clone());
        }
        self.model.processes.push(process);
        if is_final {
            self.final_procs.push((proc, fn_name));
        }
        Ok(())
    }
}

/// Whether `statement` is a dense row copy loop: every write is a blocking
/// whole-element store into one dense variable (non-net) array.
fn dense_row_loop(statement: &IrStmt, model: &IrModel) -> bool {
    fn writes(statement: &IrStmt, model: &IrModel, target: &mut Option<usize>) -> bool {
        match statement.unlocated() {
            IrStmt::For { body, .. } | IrStmt::Block(body) => body
                .iter()
                .all(|statement| writes(statement, model, target)),
            IrStmt::DeclLocal { .. } => true,
            IrStmt::Assign {
                lhs:
                    IrLhs::ArrayElem {
                        arr,
                        elem_sel: IrElemSel::Whole,
                        ..
                    },
                nba: false,
                ..
            } => {
                let array = &model.arrays[*arr];
                !array.sparse() && !array.is_net() && *target.get_or_insert(*arr) == *arr
            }
            _ => false,
        }
    }
    let mut target = None;
    matches!(statement.unlocated(), IrStmt::For { .. })
        && writes(statement, model, &mut target)
        && target.is_some()
}

/// `rhs` with its read of local `name` replaced by `value`, when it is that
/// read or a constant part select of it (the forms `alias_driver_assignments`
/// builds over the local); `None` for any other form.
fn select_from_value(rhs: &IrExpr, name: &str, value: &IrExpr) -> Option<IrExpr> {
    let reads_local =
        |expr: &IrExpr| matches!(&expr.kind, IrExprKind::LocalRead(local) if local == name);
    if reads_local(rhs) {
        return Some(value.clone());
    }
    let IrExprKind::PartSel { base, left, right } = &rhs.kind else {
        return None;
    };
    if !reads_local(base) {
        return None;
    }
    if *right == 0 && u32::try_from(*left).ok()? + 1 == value.width() {
        return Some(value.clone());
    }
    Some(IrExpr::new(
        IrExprKind::PartSel {
            base: Box::new(value.clone()),
            left: *left,
            right: *right,
        },
        rhs.width(),
        rhs.signed(),
        None,
    ))
}
