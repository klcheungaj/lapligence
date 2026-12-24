//! Classes.

use super::*;
use crate::sim::codegen::lowering::collection::data_query;
use crate::IdSet;

impl Codegen<'_> {
    pub(in super::super) fn class_field_target(&self, node: NodeId) -> Option<NodeId> {
        match self.kind(node) {
            NodeKind::Expr(ExprKind::Ref { target }) => {
                target.filter(|target| self.class_fields.contains_key(target))
            }
            // The last property on the path decides; a native record
            // property (`n.next.rec.s`) is not packed or object storage, and
            // a virtual-interface property followed by an interface member
            // (`h.vif.x`) only names the receiver.
            NodeKind::Expr(ExprKind::HierPath { refs, .. }) => {
                let last = refs.iter().rev().flatten().next().copied();
                refs.iter()
                    .rev()
                    .flatten()
                    .copied()
                    .find(|target| {
                        self.class_fields.contains_key(target)
                            || self.class_native_fields.contains_key(target)
                    })
                    .filter(|target| !self.class_native_fields.contains_key(target))
                    .filter(|target| {
                        Some(*target) == last
                            || !matches!(self.kind(*target), NodeKind::Var { ty } if ty.kind == "virtual_interface")
                    })
            }
            NodeKind::Var { .. } if self.class_fields.contains_key(&node) => Some(node),
            NodeKind::Expr(ExprKind::MemberSelect { base, member }) => {
                self.computed_handle_property(*base, member)
            }
            _ => None,
        }
    }

    /// Whether `node` is a class handle (also of a built-in class) or a fixed
    /// array of them.
    pub(in super::super) fn holds_class_handles(&self, node: NodeId) -> bool {
        let mut descriptor = self.query_descriptor(node);
        while let Some(TypeDescriptor {
            shape: TypeShape::FixedArray { element, .. },
            ..
        }) = descriptor
        {
            descriptor = Some(element);
        }
        descriptor
            .is_some_and(|ty| matches!(&ty.shape, TypeShape::Opaque { kind } if kind == "Class"))
    }

    /// Whether a write to `destination` writes a static class property or a
    /// part of one, named by its class or through an object. A member of an
    /// interface a static virtual interface property names is not one.
    pub(in super::super) fn writes_static_property(&self, destination: NodeId) -> bool {
        let root = self.selected_root(destination);
        let NodeKind::Expr(ExprKind::HierPath { refs, .. }) = self.kind(root) else {
            return self.is_static_property(root);
        };
        let mut from_last = refs
            .iter()
            .rev()
            .flatten()
            .map(|target| self.selected_root(*target))
            .peekable();
        let last = from_last.peek().copied();
        let property = from_last.find(|target| self.is_class_property(*target));
        property.is_some_and(|property| {
            let last = last == Some(property);
            self.is_static_property(property)
                && (last
                    || !matches!(self.kind(property), NodeKind::Var { ty } if ty.kind == "virtual_interface"))
        })
    }

    /// The declaration, or the member path, that the selects of `node` start
    /// from.
    fn selected_root(&self, node: NodeId) -> NodeId {
        let mut root = node;
        loop {
            root = match self.kind(root) {
                NodeKind::Expr(
                    ExprKind::BitSelect { base, .. }
                    | ExprKind::PartSelect { base, .. }
                    | ExprKind::IndexedPartSelect { base, .. }
                    | ExprKind::ArraySelect { base, .. }
                    | ExprKind::MemberSelect { base, .. },
                ) => *base,
                NodeKind::Expr(ExprKind::Ref {
                    target: Some(target),
                }) => *target,
                _ => return root,
            }
        }
    }

    fn is_class_property(&self, node: NodeId) -> bool {
        self.node(node)
            .parent
            .is_some_and(|class| self.class_nodes.contains_key(&class))
    }

    pub(in super::super) fn is_static_property(&self, node: NodeId) -> bool {
        self.is_class_property(node) && self.db.variable_lifetime(node) == VariableLifetime::Static
    }

    /// The rejection of a nonblocking write of `lhs` to instance property
    /// `field`.
    pub(in super::super) fn class_property_nba_error(
        &self,
        path: &str,
        lhs: NodeId,
        field: NodeId,
    ) -> String {
        self.locate_error(
            lhs,
            format!(
                "nonblocking assignment to class property `{}` in `{path}` is illegal \
             (IEEE 1800-2009 6.21: class properties shall not be written with nonblocking assignments)",
                self.node(field).name,
            ),
        )
    }

    /// The class of static property `node`; `None` for any other node.
    pub(in super::super) fn static_property_class(&self, node: NodeId) -> Option<NodeId> {
        self.node(node)
            .parent
            .filter(|_| self.is_static_property(node))
    }

    /// The instance record property with string, real or handle members
    /// that a member path writes when it is the last property on the path
    /// (`c.r`, `c.r.s`, `c.r.arr[1]`); [`Self::class_field_target`] leaves it
    /// out because it is neither packed nor object storage.
    pub(in super::super) fn class_native_field_target(&self, node: NodeId) -> Option<NodeId> {
        let NodeKind::Expr(ExprKind::HierPath { refs, .. }) = self.kind(node) else {
            return None;
        };
        refs.iter()
            .rev()
            .flatten()
            .copied()
            .find(|target| {
                self.class_fields.contains_key(target)
                    || self.class_native_fields.contains_key(target)
            })
            .filter(|target| self.class_native_fields.contains_key(target))
    }

    /// The computed handle base of a property target (`get().v`,
    /// `get().a[i]`) whose evaluation has effects, if any.
    pub(in super::super) fn effectful_computed_receiver(&self, target: NodeId) -> Option<NodeId> {
        let mut node = target;
        while let NodeKind::Expr(
            ExprKind::BitSelect { base, .. }
            | ExprKind::PartSelect { base, .. }
            | ExprKind::IndexedPartSelect { base, .. }
            | ExprKind::ArraySelect { base, .. },
        ) = self.kind(node)
        {
            node = *base;
        }
        match self.kind(node) {
            NodeKind::Expr(ExprKind::MemberSelect { base, member })
                if self.computed_handle_property(*base, member).is_some()
                    && !self.side_effect_free(*base) =>
            {
                Some(*base)
            }
            _ => None,
        }
    }

    /// The instance property `member` of the class a computed handle value
    /// (`q.pop_front().v`, `get().v`) names, found in its static class or
    /// the nearest base class that declares it (SV 8.4, 8.13).
    fn computed_handle_property(&self, base: NodeId, member: &str) -> Option<NodeId> {
        let descriptor = self.query_descriptor(base)?;
        if descriptor.info.kind != "class" {
            return None;
        }
        let mut class = self.db.class_for_type(descriptor.id);
        while let Some(current) = class {
            if let Some(field) = self.node(current).children.iter().copied().find(|child| {
                self.class_fields.contains_key(child) && self.node(*child).name == member
            }) {
                return Some(field);
            }
            class = self
                .db
                .class_metadata(current)
                .and_then(|metadata| metadata.base);
        }
        None
    }

    /// The record property `member` of the class a computed handle value
    /// (`get().r`) names, with its storage.
    fn computed_handle_record(&self, base: NodeId, member: &str) -> Option<(NodeId, usize)> {
        let descriptor = self.query_descriptor(base)?;
        if descriptor.info.kind != "class" {
            return None;
        }
        let mut class = self.db.class_for_type(descriptor.id);
        while let Some(current) = class {
            let found = self.node(current).children.iter().find_map(|child| {
                let value = self.class_native_fields.get(child)?;
                (self.node(*child).name == member).then_some((*child, *value))
            });
            if found.is_some() {
                return found;
            }
            class = self
                .db
                .class_metadata(current)
                .and_then(|metadata| metadata.base);
        }
        None
    }

    /// The container property `member` of the class a computed handle value
    /// (`get().q`) names, with its storage.
    fn computed_handle_container(&self, base: NodeId, member: &str) -> Option<(NodeId, usize)> {
        let descriptor = self.query_descriptor(base)?;
        if descriptor.info.kind != "class" {
            return None;
        }
        let mut class = self.db.class_for_type(descriptor.id);
        while let Some(current) = class {
            let found = self.node(current).children.iter().find_map(|child| {
                let info = self.container_globals.get(child)?;
                (self.node(*child).name == member
                    && self.model.containers[info.ir].class_field.is_some())
                .then_some((*child, info.ir))
            });
            if found.is_some() {
                return found;
            }
            class = self
                .db
                .class_metadata(current)
                .and_then(|metadata| metadata.base);
        }
        None
    }

    pub(in super::super) fn is_class_method_call(&self, node: NodeId) -> bool {
        let callee = match self.kind(node) {
            NodeKind::MethodCall { callee, .. } | NodeKind::FuncCall { callee, .. } => *callee,
            _ => None,
        };
        callee.is_some_and(|callee| self.class_method_owner(callee).is_some())
    }

    /// Find the class owning a method declaration. Out-of-block methods are
    /// represented by a method-prototype wrapper between the executable
    /// subroutine and its class, so checking only the immediate parent loses
    /// the class receiver for those calls.
    pub(in super::super) fn class_method_owner(&self, callee: NodeId) -> Option<NodeId> {
        let mut current = Some(callee);
        while let Some(node) = current {
            if self.class_nodes.contains_key(&node) {
                return Some(node);
            }
            current = self.node(node).parent;
        }
        None
    }

    /// Whether a class call should use the runtime override selected by its
    /// receiver's nominal class.  `super` explicitly suppresses virtual
    /// dispatch and therefore binds to the declaring base implementation.
    pub(in super::super) fn class_method_virtual_dispatch(&self, node: NodeId) -> bool {
        let (callee, receiver, is_super) = match self.kind(node) {
            NodeKind::MethodCall {
                callee, receiver, ..
            } => (*callee, *receiver, false),
            NodeKind::FuncCall {
                callee, is_super, ..
            } => (*callee, None, *is_super),
            _ => return false,
        };
        if is_super {
            return false;
        }
        if receiver.is_some_and(|receiver| {
            matches!(
                self.kind(receiver),
                NodeKind::Expr(ExprKind::NewClass {
                    is_super_class: true,
                    ..
                })
            )
        }) {
            return false;
        }
        callee.is_some_and(|callee| {
            matches!(
                self.kind(callee),
                NodeKind::FuncTask {
                    is_virtual: true,
                    ..
                }
            ) && !matches!(
                self.kind(callee),
                NodeKind::FuncTask {
                    is_static: true,
                    ..
                }
            )
        })
    }

    /// Resolve the receiver for a class subroutine call. Explicit receivers
    /// are evaluated at the call site; an omitted receiver means `this` when
    /// lowering a method body (or a fresh allocation's constructor body).
    pub(in super::super) fn class_method_receiver(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrChandleExpr>, String> {
        let (callee, explicit) = match self.kind(node) {
            NodeKind::MethodCall {
                callee, receiver, ..
            } => (*callee, *receiver),
            NodeKind::FuncCall { callee, .. } => (*callee, None),
            _ => return Ok(None),
        };
        let Some(callee) = callee else {
            return Err("class method call has no resolved callee".to_owned());
        };
        if self.class_method_owner(callee).is_none() {
            return Ok(None);
        }
        if matches!(
            self.kind(callee),
            NodeKind::FuncTask {
                is_static: true,
                ..
            }
        ) {
            return Ok(None);
        }
        if let Some(explicit) = explicit {
            let handle = self.lower_chandle(path, explicit)?;
            return Ok(Some(self.required_handle(
                handle,
                "method call",
                path,
                node,
            )));
        }
        // A constraint function of the randomized object (18.5.11).
        let owner = self
            .class_method_owner(callee)
            .and_then(|class| self.class_nodes.get(&class).copied());
        if let Some(receiver) = self
            .rand_receiver_for(owner)
            .filter(|_| !self.names_caller(node))
        {
            return Ok(Some(receiver));
        }
        self.class_init_receiver
            .clone()
            .or_else(|| self.method_receiver())
            .map(Some)
            .ok_or_else(|| "class method call has no receiver".to_owned())
    }

    /// `what` addressed to `node`'s scope, line and column for a run-time
    /// error report.
    pub(in super::super) fn source_site(&self, what: &str, path: &str, node: NodeId) -> String {
        let source = self.node(node);
        if source.line == 0 {
            format!("{what} at {path}")
        } else {
            format!("{what} at {path}:{}:{}", source.line, source.col)
        }
    }

    /// The site of a null-handle check ([`IrChandleExpr::Required`]): `what`
    /// the check guards, the unit separator, then the framed site the
    /// run-time error reports at (`llg_rt_failed_access` in the runtime): the
    /// scope, the separator and `node`'s `source_location`. A node without
    /// a position gives the scope alone.
    pub(in super::super) fn required_site(&self, what: &str, path: &str, node: NodeId) -> String {
        if self.node(node).line == 0 {
            format!("{what}\u{1f}{path}")
        } else {
            format!("{what}\u{1f}{path}\u{1f}{}", self.source_location(node))
        }
    }

    /// The mailbox or semaphore `receiver` of method call `node`, checked
    /// against null.
    pub(in super::super) fn synchronization_receiver(
        &mut self,
        path: &str,
        node: NodeId,
        receiver: NodeId,
        object: IrSynchronization,
        method: &str,
    ) -> Result<IrChandleExpr, String> {
        Ok(IrChandleExpr::RequiredSynchronization {
            handle: Box::new(self.lower_chandle(path, receiver)?),
            object,
            site: self.required_site(method, path, node),
        })
    }

    /// The process `receiver` of method call `node`, checked against null.
    pub(in super::super) fn process_receiver(
        &mut self,
        path: &str,
        node: NodeId,
        receiver: NodeId,
        method: &str,
    ) -> Result<IrProcessExpr, String> {
        let handle = self.lower_process(path, receiver)?;
        Ok(match handle {
            IrProcessExpr::SelfHandle => handle,
            handle => IrProcessExpr::Required {
                handle: Box::new(handle),
                site: self.required_site(&format!("process::{method}"), path, node),
            },
        })
    }

    /// `handle` checked against null where `node` uses it (SV 8.4), with
    /// the run-time error addressed to the use's scope, line and column.
    /// The implicit `this` of a method body is checked at method entry.
    fn required_handle(
        &self,
        handle: IrChandleExpr,
        what: &str,
        path: &str,
        node: NodeId,
    ) -> IrChandleExpr {
        if matches!(
            handle,
            IrChandleExpr::Required { .. }
                | IrChandleExpr::Construct(_)
                | IrChandleExpr::CopyClass { .. }
        ) {
            return handle;
        }
        IrChandleExpr::Required {
            handle: Box::new(handle),
            site: self.required_site(what, path, node),
        }
    }

    pub(in super::super) fn native_access_symbol(
        &mut self,
        receiver: IrChandleExpr,
        kind: crate::sim::ir::IrNativeAccessKind,
    ) -> String {
        self.native_access_symbol_at(receiver, kind, None)
    }

    pub(in super::super) fn native_access_symbol_at(
        &mut self,
        receiver: IrChandleExpr,
        kind: crate::sim::ir::IrNativeAccessKind,
        site: Option<String>,
    ) -> String {
        let name = format!("_llg_access_{}", self.model.native_accesses.len());
        self.model
            .native_accesses
            .push(crate::sim::ir::IrNativeAccess {
                name: name.clone(),
                receiver,
                kind,
                site,
                item_path: Vec::new(),
                function: self.cur_fn_ir,
            });
        name
    }

    pub(in super::super) fn class_receiver_for(
        &mut self,
        path: &str,
        node: NodeId,
        field: NodeId,
    ) -> Result<IrChandleExpr, String> {
        if let Some(receiver) = self.explicit_class_receiver(path, node, field)? {
            return Ok(receiver);
        }
        // A covergroup argument inside its covergroup body or option.
        if let Some(receiver) = self.coverage_receiver_for(field) {
            return Ok(receiver);
        }
        // A property of the randomized object inside its constraints.
        if let Some(receiver) = self
            .rand_receiver_for(self.class_fields.get(&field).map(|(class, _)| *class))
            .filter(|_| !self.names_caller(node))
        {
            return Ok(receiver);
        }
        self.class_init_receiver
            .clone()
            .or_else(|| self.method_receiver())
            .ok_or_else(|| {
                format!(
                    "class property `{}` has no receiver in `{path}`",
                    self.node(field).name
                )
            })
    }

    /// Before lowering statement `h`, give every class container property
    /// its operands select through an explicit handle (`h.q`, `n.next.q`) a
    /// receiver-qualified alias of the property's per-object container
    /// (SIM-011). Nested statements are prepared when they are lowered. A
    /// computed handle (`list[i].q`, `f().q`) is evaluated once into a handle
    /// local the alias reads: before the statement, or before the evaluation
    /// of the operand it belongs to when that operand is evaluated lazily or
    /// repeatedly (`receiver_roots`). Returns those operands.
    pub(in super::super) fn qualify_class_containers(
        &mut self,
        path: &str,
        h: NodeId,
    ) -> Result<Vec<NodeId>, String> {
        let bodies = self.statement_bodies(h);
        let mut pending = vec![(h, ReceiverScope::Statement)];
        let mut visited = IdSet::new();
        // Properties of computed handles, innermost and leftmost last: a
        // handle may itself read such a property (`list[i].sub[j].q`).
        let mut computed = Vec::new();
        while let Some((node, scope)) = pending.pop() {
            // Operand expressions only: nested statements and declarations
            // are prepared in their own context.
            if !visited.insert(node)
                || (node != h
                    && !matches!(
                        self.kind(node),
                        NodeKind::Expr(_)
                            | NodeKind::MethodCall { .. }
                            | NodeKind::FuncCall { .. }
                            | NodeKind::SysCall { .. }
                    ))
            {
                continue;
            }
            let lazy = self.lazy_operands(h, node);
            let child_scope = |child: NodeId| {
                let scope = if scope == ReceiverScope::Body || bodies.contains(&child) {
                    ReceiverScope::Body
                } else if lazy.contains(&child) {
                    ReceiverScope::Operand(child)
                } else {
                    scope
                };
                (child, scope)
            };
            pending.extend(self.node(node).children.iter().copied().map(child_scope));
            let mut references = Vec::new();
            self.kind(node).append_references(&mut references);
            pending.extend(references.into_iter().map(child_scope));
            let refs = match self.kind(node) {
                NodeKind::Expr(ExprKind::HierPath { refs, .. }) => refs,
                NodeKind::Expr(ExprKind::MemberSelect { base, member }) => {
                    if self.computed_receiver_aliases.contains_key(&node) {
                        computed.push((node, scope));
                    } else if let Some((field, container)) =
                        self.computed_handle_container(*base, member)
                    {
                        self.computed_receiver_aliases
                            .insert(node, ReceiverAlias::UnqualifiedContainer(field, container));
                        computed.push((node, scope));
                    } else if let Some((field, value)) = self.computed_handle_record(*base, member)
                    {
                        self.computed_receiver_aliases
                            .insert(node, ReceiverAlias::UnqualifiedNative(field, value));
                        computed.push((node, scope));
                    }
                    continue;
                }
                _ => continue,
            };
            if self.computed_receiver_aliases.contains_key(&node) {
                computed.push((node, scope));
                continue;
            }
            if self.receiver_containers.contains_key(&node)
                || self.receiver_native_values.contains_key(&node)
            {
                continue;
            }
            // A native record property: the selection may continue into
            // its members (`n.rec.s`).
            let native = refs
                .iter()
                .rev()
                .flatten()
                .find_map(|target| self.class_native_fields.get(target).map(|v| (*target, *v)));
            if let Some((field, value)) = native {
                match self.explicit_class_receiver(path, node, field) {
                    Ok(None) => {}
                    Ok(Some(receiver)) if self.renders_plain(&receiver) => {
                        let alias = self.class_native_alias(value, receiver);
                        self.receiver_native_values.insert(node, alias);
                    }
                    // Lowered again once any handle it reads is qualified.
                    _ => {
                        self.computed_receiver_aliases
                            .insert(node, ReceiverAlias::UnqualifiedNative(field, value));
                        computed.push((node, scope));
                    }
                }
                continue;
            }
            let Some(field) = refs.last().copied().flatten() else {
                continue;
            };
            let Some(container) = self
                .container_globals
                .get(&field)
                .map(|info| info.ir)
                .filter(|ir| self.model.containers[*ir].class_field.is_some())
            else {
                continue;
            };
            match self.explicit_class_receiver(path, node, field) {
                Ok(None) => {}
                Ok(Some(receiver)) if self.renders_plain(&receiver) => {
                    let alias = self.class_container_alias(container, receiver);
                    self.receiver_containers.insert(node, alias);
                }
                _ => {
                    self.computed_receiver_aliases
                        .insert(node, ReceiverAlias::UnqualifiedContainer(field, container));
                    computed.push((node, scope));
                }
            }
        }
        // A handle that an effect of the statement precedes in evaluation
        // order is evaluated where its use starts (decision EO-D4).
        let placed = self.receiver_uses_after_effects(h, &computed);
        let late_target = if computed.is_empty() {
            None
        } else {
            self.late_located_target(h)
        };
        let mut roots = Vec::new();
        for (node, scope) in computed.into_iter().rev() {
            let scope = match placed.iter().find(|(path, _)| *path == node) {
                Some((_, start)) if scope == ReceiverScope::Statement => {
                    ReceiverScope::Operand(*start)
                }
                _ if scope == ReceiverScope::Statement
                    && late_target.is_some_and(|target| self.nesting().contains(target, node)) =>
                {
                    ReceiverScope::Target
                }
                _ => scope,
            };
            // A statement of its own is prepared when it is lowered.
            if scope != ReceiverScope::Body {
                self.qualify_computed_receiver(path, h, node, scope, &mut roots)?;
            }
        }
        Ok(roots)
    }

    /// The properties among `computed` (evaluated with statement `h`) that
    /// an effect of `h` precedes in evaluation order, each with the operand
    /// its use starts at, as [`Self::uses_after_effects_with`] orders the
    /// views of interface members. An operand lowered as a value, an input
    /// actual among them, evaluates a handle of its own when its lowering
    /// starts, and an output or inout actual at its place among the actuals
    /// (decision EO-D3); the statement's target keeps the statement's
    /// handle, which `late_located_target` places.
    fn receiver_uses_after_effects(
        &self,
        h: NodeId,
        computed: &[(NodeId, ReceiverScope)],
    ) -> Vec<(NodeId, NodeId)> {
        let uses: Vec<NodeId> = computed
            .iter()
            .filter(|(_, scope)| *scope == ReceiverScope::Statement)
            .map(|(node, _)| *node)
            .collect();
        let hoists = matches!(&self.pending_hoists, Some((statement, _)) if *statement == h);
        if uses.is_empty() || !(hoists || self.has_evaluation_effect(h)) {
            return Vec::new();
        }
        let path_of = |node: NodeId| {
            let mut current = node;
            loop {
                if uses.contains(&current) {
                    return Some(current);
                }
                current = match self.kind(current) {
                    // A select of a property names the property's declaration
                    // as its base and holds the path as its first operand.
                    NodeKind::Expr(
                        ExprKind::ArraySelect { base, .. }
                        | ExprKind::BitSelect { base, .. }
                        | ExprKind::PartSelect { base, .. }
                        | ExprKind::IndexedPartSelect { base, .. },
                    ) if !matches!(self.kind(*base), NodeKind::Expr(_)) => {
                        *self.node(current).children.first()?
                    }
                    NodeKind::Expr(
                        ExprKind::ArraySelect { base, .. }
                        | ExprKind::BitSelect { base, .. }
                        | ExprKind::PartSelect { base, .. }
                        | ExprKind::IndexedPartSelect { base, .. }
                        | ExprKind::MemberSelect { base, .. },
                    ) => *base,
                    NodeKind::Expr(ExprKind::HierPath { refs, .. }) => {
                        match refs.first().copied().flatten() {
                            Some(first) if matches!(self.kind(first), NodeKind::Expr(_)) => first,
                            _ => return None,
                        }
                    }
                    NodeKind::SysCall { name } if data_query(name) => {
                        *self.node(current).children.first()?
                    }
                    NodeKind::MethodCall {
                        receiver: Some(receiver),
                        ..
                    } => *receiver,
                    _ => return None,
                };
            }
        };
        let target = match self.kind(h) {
            NodeKind::Stmt(StmtKind::Assign { .. }) => self.node(h).children.first().copied(),
            _ => None,
        };
        self.uses_after_effects_with(h, &uses, &path_of, true)
            .into_iter()
            .filter(|(_, start)| Some(*start) != target && *start != h)
            .collect()
    }

    /// The expressions that compute the handle a class property read
    /// through a computed handle selects through (`list[i]` of `list[i].q`,
    /// `list[i].sub` of `list[i].sub.q`): the frontend keeps them as the
    /// path's children.
    pub(in super::super) fn computed_receiver_handles(&self, node: NodeId) -> Option<Vec<NodeId>> {
        if !self.computed_receiver_aliases.contains_key(&node) {
            return None;
        }
        match self.kind(node) {
            NodeKind::Expr(ExprKind::MemberSelect { base, .. }) => Some(vec![*base]),
            NodeKind::Expr(ExprKind::HierPath { .. }) => Some(self.node(node).children.clone()),
            _ => None,
        }
    }

    /// Whether `receiver` is a plain handle read all the way down: a handle
    /// property read (`a.b.c`) is one only if its own receiver is. Lookups
    /// start at the newest access, the one just lowered.
    fn renders_plain(&self, receiver: &IrChandleExpr) -> bool {
        let mut current = receiver;
        loop {
            if !current.is_plain_receiver() {
                return false;
            }
            current = match current {
                IrChandleExpr::Required { handle, .. } => handle,
                IrChandleExpr::LocalRead(name) => {
                    let access = self
                        .model
                        .native_accesses
                        .iter()
                        .rev()
                        .find(|access| &access.name == name);
                    match access {
                        Some(access) => &access.receiver,
                        None => return true,
                    }
                }
                _ => return true,
            };
        }
    }

    /// The handle declarations of operand `node` when an evaluation of it
    /// starts. The caller lowers the operand and ends with
    /// `leave_receiver_root`.
    pub(in super::super) fn enter_receiver_root(&mut self, node: NodeId) -> Option<Vec<IrStmt>> {
        if self.receiver_roots.is_empty() {
            return None;
        }
        self.receiver_roots.remove(&node)
    }

    /// The handle declarations of operand `node`, which the caller runs
    /// where the operand's evaluation starts and no lowering of the operand
    /// repeats.
    pub(in super::super) fn take_receiver_root(&mut self, node: NodeId) -> Option<Vec<IrStmt>> {
        let before = self.enter_receiver_root(node)?;
        self.receiver_roots_lowered.insert(node);
        Some(before)
    }

    /// The operand may be lowered again (a loop condition, a specialization).
    pub(in super::super) fn leave_receiver_root(&mut self, node: NodeId, before: &[IrStmt]) {
        self.receiver_roots.insert(node, before.to_vec());
        self.receiver_roots_lowered.insert(node);
    }

    /// Operands of `node` that its statement `h` may skip or evaluate more
    /// than once, so a handle they compute cannot be evaluated before `h`.
    fn lazy_operands(&self, h: NodeId, node: NodeId) -> Vec<NodeId> {
        match self.kind(node) {
            // A wait evaluates its condition again at each change it waits on.
            NodeKind::Stmt(StmtKind::For { cond, .. })
            | NodeKind::Stmt(StmtKind::While { cond, .. })
            | NodeKind::Stmt(StmtKind::DoWhile { cond, .. })
            | NodeKind::Stmt(StmtKind::Wait { cond })
                if node == h =>
            {
                vec![*cond]
            }
            // An event control evaluates each source when it arms and after
            // each wake, and a qualifier when its source changes.
            NodeKind::Stmt(StmtKind::EventControl { specs, .. }) if node == h => {
                let mut sources = Vec::new();
                for spec in specs {
                    spec.referenced_nodes(&mut sources);
                }
                sources
            }
            // A report formatted after its statement (`$strobe`, `$monitor`)
            // evaluates each argument where it prints.
            NodeKind::SysCall { name }
                if node == h && super::super::statements::deferred_display_task(name) =>
            {
                self.node(h).children.clone()
            }
            // `foreach (get().q[i])` evaluates the array at each bound check.
            NodeKind::Stmt(StmtKind::Foreach { .. }) if node == h => self
                .node(h)
                .children
                .iter()
                .copied()
                .filter(|child| {
                    matches!(
                        self.kind(*child),
                        NodeKind::Expr(ExprKind::HierPath { .. } | ExprKind::MemberSelect { .. })
                    )
                })
                .collect(),
            NodeKind::Expr(ExprKind::Operation {
                op: Operation::LogicalAnd | Operation::LogicalOr | Operation::Conditional,
                operands,
                ..
            }) => operands.get(1..).unwrap_or_default().to_vec(),
            // An array method's `with` expression runs per element.
            NodeKind::MethodCall { receiver, .. } if self.db.method_call_has_with_clause(node) => {
                self.node(node)
                    .children
                    .iter()
                    .copied()
                    .filter(|child| Some(*child) != *receiver)
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// The statements nested directly in statement `h`, which may be calls
    /// that look like operands.
    fn statement_bodies(&self, h: NodeId) -> Vec<NodeId> {
        let NodeKind::Stmt(statement) = self.kind(h) else {
            return Vec::new();
        };
        match statement {
            StmtKind::Begin => self.node(h).children.clone(),
            StmtKind::IfElse {
                if_true, if_false, ..
            } => std::iter::once(*if_true).chain(*if_false).collect(),
            StmtKind::For {
                init, incr, body, ..
            } => init.iter().chain(incr).chain([body]).copied().collect(),
            StmtKind::While { body, .. }
            | StmtKind::DoWhile { body, .. }
            | StmtKind::Repeat { body, .. }
            | StmtKind::Forever { body }
            | StmtKind::Foreach { body, .. } => vec![*body],
            StmtKind::EventControl { body, .. } => body.iter().copied().collect(),
            StmtKind::Case { items, .. } => items.iter().filter_map(|item| item.body).collect(),
            StmtKind::PatternCase { items, default, .. } => {
                items.iter().map(|item| item.body).chain(*default).collect()
            }
            StmtKind::RandCase { items } => items.iter().map(|item| item.body).collect(),
            StmtKind::Fork { branches, .. } => branches.clone(),
            StmtKind::ImmediateAssertion {
                if_true, if_false, ..
            }
            | StmtKind::ConcurrentAssertion {
                if_true, if_false, ..
            } => if_true.iter().chain(if_false).copied().collect(),
            StmtKind::WaitOrder {
                if_true, if_false, ..
            } => if_true.iter().chain(if_false).copied().collect(),
            StmtKind::Wait { cond } => self
                .node(h)
                .children
                .iter()
                .copied()
                .filter(|child| child != cond)
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Whether statement `h` evaluates its operands in place, or evaluates
    /// its handles where it evaluates the operand that names them: a wait
    /// with each evaluation of its condition, an event control at each
    /// evaluation of a source and a deferred report (`$strobe`, `$monitor`)
    /// where it prints.
    fn computed_receivers_allowed(&self, h: NodeId) -> bool {
        matches!(
            self.kind(h),
            NodeKind::Stmt(
                StmtKind::Assign { .. }
                    | StmtKind::IfElse { .. }
                    | StmtKind::Case { .. }
                    | StmtKind::For { .. }
                    | StmtKind::While { .. }
                    | StmtKind::DoWhile { .. }
                    | StmtKind::Repeat { .. }
                    | StmtKind::Foreach { .. }
                    | StmtKind::Return { .. }
                    | StmtKind::VariableDecl { .. }
                    | StmtKind::Wait { .. }
                    | StmtKind::EventControl { .. },
            ) | NodeKind::Var { .. }
                | NodeKind::FuncCall { .. }
                | NodeKind::MethodCall { .. }
                | NodeKind::Expr(_)
                | NodeKind::SysCall { .. }
        )
    }

    fn qualify_computed_receiver(
        &mut self,
        path: &str,
        h: NodeId,
        node: NodeId,
        scope: ReceiverScope,
        roots: &mut Vec<NodeId>,
    ) -> Result<(), String> {
        let alias = self.computed_receiver_aliases[&node];
        let field = match alias {
            ReceiverAlias::UnqualifiedNative(field, _)
            | ReceiverAlias::UnqualifiedContainer(field, _)
            | ReceiverAlias::Native(field)
            | ReceiverAlias::Container(field) => field,
        };
        let receiver = self
            .explicit_class_receiver(path, node, field)?
            .ok_or_else(|| {
                format!(
                    "computed receiver of `{}` has no handle",
                    self.node(field).name
                )
            })?;
        let plain = self.renders_plain(&receiver);
        if !plain && !self.computed_receivers_allowed(h) {
            let what = if matches!(
                alias,
                ReceiverAlias::UnqualifiedNative(..) | ReceiverAlias::Native(_)
            ) {
                "record"
            } else {
                "container"
            };
            return Err(format!(
                "class {what} property `{}` in `{path}` is selected through a handle that is not a variable, formal or property; assign the handle to a variable first (SIM-011)",
                self.node(field).name
            ));
        }
        let receiver = if plain {
            receiver
        } else {
            let (handle, site) = match receiver {
                IrChandleExpr::Required { handle, site } => (*handle, Some(site)),
                other => (other, None),
            };
            let name = format!("_llg_cr{}", node.0);
            // A wait arms on the handles its last check evaluated: the handle
            // of an operand inside its condition that the check skipped stays
            // null, so the wait does not arm on it.
            let wait_condition = match (scope, self.kind(h)) {
                (ReceiverScope::Operand(root), NodeKind::Stmt(StmtKind::Wait { cond }))
                    if *cond != root =>
                {
                    Some(*cond)
                }
                _ => None,
            };
            let declare = match wait_condition {
                Some(condition) => {
                    if !roots.contains(&condition) {
                        roots.push(condition);
                    }
                    self.receiver_roots
                        .entry(condition)
                        .or_default()
                        .push(IrStmt::Object(Box::new(IrObjectStmt::ChandleDeclareLocal(
                            name.clone(),
                            None,
                        ))));
                    IrStmt::Object(Box::new(IrObjectStmt::ChandleAssignLocal(
                        name.clone(),
                        handle,
                    )))
                }
                None => IrStmt::Object(Box::new(IrObjectStmt::ChandleDeclareLocal(
                    name.clone(),
                    Some(handle),
                ))),
            };
            match scope {
                ReceiverScope::Operand(root) => {
                    if !roots.contains(&root) {
                        roots.push(root);
                    }
                    self.receiver_roots.entry(root).or_default().push(declare);
                }
                ReceiverScope::Target => self.target_receivers.push(declare),
                _ => self.receiver_prelude.push(declare),
            }
            let local = IrChandleExpr::LocalRead(name);
            match site {
                Some(site) => IrChandleExpr::Required {
                    handle: Box::new(local),
                    site,
                },
                None => local,
            }
        };
        match alias {
            ReceiverAlias::UnqualifiedNative(field, value) => {
                let alias = self.class_native_alias(value, receiver);
                self.receiver_native_values.insert(node, alias);
                self.computed_receiver_aliases
                    .insert(node, ReceiverAlias::Native(field));
            }
            ReceiverAlias::UnqualifiedContainer(field, container) => {
                let alias = self.class_container_alias(container, receiver);
                self.receiver_containers.insert(node, alias);
                self.computed_receiver_aliases
                    .insert(node, ReceiverAlias::Container(field));
            }
            // The alias reads the same local name in every lowering.
            ReceiverAlias::Native(_) | ReceiverAlias::Container(_) => {}
        }
        Ok(())
    }

    /// A receiver-qualified alias of native record class property `value`.
    pub(in super::super) fn class_native_alias(
        &mut self,
        value: usize,
        receiver: IrChandleExpr,
    ) -> usize {
        // Its companions, the object's container fields, are read through
        // the same handle.
        let companions = self.model.native_values[value]
            .companions
            .clone()
            .into_iter()
            .map(|companion| self.class_container_alias(companion, receiver.clone()))
            .collect();
        let alias = self.model.native_values.len();
        let mut storage = self.model.native_values[value].clone();
        storage.c_name = format!("{}_via_{alias}", storage.c_name);
        storage.receiver = Some(receiver);
        storage.companions = companions;
        self.model.native_values.push(storage);
        if let Some(declaration) = self.native_value_layouts.get(&value).copied() {
            self.native_value_layouts.insert(alias, declaration);
        }
        alias
    }

    /// A receiver-qualified alias of class container property `container`.
    pub(in super::super) fn class_container_alias(
        &mut self,
        container: usize,
        receiver: IrChandleExpr,
    ) -> usize {
        let alias = self.model.containers.len();
        let mut storage = self.model.containers[container].clone();
        storage.c_name = format!("{}_via_{alias}", storage.c_name);
        storage.receiver = Some(receiver);
        self.model.containers.push(storage);
        self.container_types_like.insert(alias, container);
        if let Some(range) = self.fixed_view_ranges.get(&container).copied() {
            self.fixed_view_ranges.insert(alias, range);
        }
        if let Some(dimensions) = self.fixed_view_dims.get(&container).cloned() {
            self.fixed_view_dims.insert(alias, dimensions);
        }
        alias
    }

    /// The receiver of class property `field` that path expression `node`
    /// names explicitly, or `None` for the enclosing method's `this`.
    fn explicit_class_receiver(
        &mut self,
        path: &str,
        node: NodeId,
        field: NodeId,
    ) -> Result<Option<IrChandleExpr>, String> {
        // A property of a computed handle: the base is evaluated once per
        // access, like any other receiver expression.
        if let NodeKind::Expr(ExprKind::MemberSelect { base, .. }) = self.kind(node) {
            let base = *base;
            let handle = match self.computed_receivers.get(&base) {
                Some(captured) => captured.clone(),
                None => self.lower_chandle(path, base)?,
            };
            return Ok(Some(self.required_handle(
                handle,
                "property access",
                path,
                node,
            )));
        }
        if let NodeKind::Expr(ExprKind::HierPath { refs, .. }) = self.kind(node) {
            // The property is the last path component naming it: a chain
            // such as `n.next.next` names the same declaration twice.
            let end = refs
                .iter()
                .rposition(|reference| *reference == Some(field))
                .unwrap_or(refs.len());
            // An object that a virtual interface's member refers to: the
            // interface has no slot for such a member.
            if refs[..end]
                .iter()
                .flatten()
                .any(|target| self.virtual_interface_spelling(*target).is_some())
            {
                self.virtual_interface_access(path, node, false)?;
            }
            // A property selected through a handle property (`n.next.val`,
            // SV 8.4) has that property's value as its receiver, not the
            // first handle variable of the path. The frontend keeps the
            // selected handle expression as the access's base child.
            if end > 0
                && refs[end - 1].is_some_and(|previous| {
                    (self.class_fields.contains_key(&previous) || self.is_static_property(previous))
                        && matches!(
                            self.kind(previous),
                            // Covergroup handle arguments are fields too.
                            NodeKind::Var { ty } | NodeKind::FuncArg { ty, .. }
                                if is_handle_kind(&ty.kind)
                        )
                })
            {
                // The frontend nests each member access in the next: descend
                // to the access that ends at the handle property.
                let mut base = None;
                let mut current = node;
                while let [child] = self.node(current).children.as_slice() {
                    let child = *child;
                    match self.kind(child) {
                        NodeKind::Expr(ExprKind::HierPath { refs: prefix, .. })
                            if prefix.len() > end =>
                        {
                            current = child;
                        }
                        _ => {
                            base = Some(child);
                            break;
                        }
                    }
                }
                let Some(base) = base else {
                    return Err(format!(
                        "class property `{}` selected through a handle property has no base expression in `{path}`",
                        self.node(field).name
                    ));
                };
                let handle = self.lower_chandle(path, base)?;
                return Ok(Some(self.required_handle(
                    handle,
                    "property access",
                    path,
                    node,
                )));
            }
            if let Some(base) = refs[..end].iter().flatten().find(|base| {
                self.object_of(path, **base).is_some()
                    || self.is_container_chandle_expr(**base)
                    || self.is_subroutine_handle_local(**base)
            }) {
                let handle = self.lower_chandle(path, *base)?;
                return Ok(Some(self.required_handle(
                    handle,
                    "property access",
                    path,
                    node,
                )));
            }
            // A handle member below a selected record element (`r.e[k].h.v`):
            // the frontend nests the access to the handle.
            let mut current = node;
            while let [child] = self.node(current).children.as_slice() {
                let child = *child;
                let selected = match self.kind(child) {
                    NodeKind::Expr(ExprKind::HierPath { .. }) => self.selected_member_path(child),
                    // `r.h[k].v`: a run-time element of a handle member array.
                    NodeKind::Expr(ExprKind::ArraySelect { .. }) => {
                        self.native_member_select(path, child)?.is_some()
                    }
                    _ => break,
                };
                if selected {
                    let handle = self.lower_chandle(path, child)?;
                    return Ok(Some(self.required_handle(
                        handle,
                        "property access",
                        path,
                        node,
                    )));
                }
                current = child;
            }
            if let Some(receiver) = self.record_handle_receiver(refs, node, field)? {
                return Ok(Some(self.required_handle(
                    receiver,
                    "property access",
                    path,
                    node,
                )));
            }
            // A handle member of a record element (`q[i].h.v`): the base
            // expression is the frontend's child of the property access.
            if let [base] = self.node(node).children.as_slice() {
                let base = *base;
                if self.element_leaf_kind(base) == Some(crate::sim::ir::IrClassFieldType::Chandle) {
                    let handle = self.lower_chandle(path, base)?;
                    return Ok(Some(self.required_handle(
                        handle,
                        "property access",
                        path,
                        node,
                    )));
                }
            }
        }
        Ok(None)
    }

    /// A class-handle formal or local of the subroutine being lowered, or
    /// one a fork branch captured from its parent: `lower_chandle` resolves
    /// its activation storage by declaration identity.
    fn is_subroutine_handle_local(&self, declaration: NodeId) -> bool {
        self.capture_locals.contains_key(&declaration)
            || self
                .func
                .as_ref()
                .is_some_and(|function| function.chandle_read.contains_key(&declaration))
            || self.proc_semaphore_local_name(declaration).is_some()
    }

    /// A class handle stored as a record member (`r.h.v`, SIM-007): the
    /// handle leaf of a module record or native subroutine value named by
    /// the path between the record and the property.
    fn record_handle_receiver(
        &mut self,
        refs: &[Option<NodeId>],
        node: NodeId,
        field: NodeId,
    ) -> Result<Option<IrChandleExpr>, String> {
        let NodeKind::Expr(ExprKind::HierPath { parts, .. }) = self.kind(node) else {
            return Ok(None);
        };
        let Some(end) = refs.iter().position(|reference| *reference == Some(field)) else {
            return Ok(None);
        };
        let parts = parts.clone();
        for (index, reference) in refs[..end].iter().enumerate() {
            let Some(root) = reference else {
                continue;
            };
            let member_path: Vec<AggregatePathPart> = parts[index + 1..end]
                .iter()
                .cloned()
                .map(AggregatePathPart::Member)
                .collect();
            if member_path.is_empty() {
                continue;
            }
            if let Some(value) = self.native_roots.get(root).copied() {
                return self.native_handle_leaf(value, &member_path);
            }
            if let Some(aggregate) = self.unpacked_aggregates.get(root) {
                return Ok(aggregate
                    .leaves
                    .iter()
                    .find(|leaf| leaf.path == member_path)
                    .and_then(|leaf| leaf.object)
                    .filter(|object| {
                        self.model.objects[*object].ty == crate::sim::ir::IrObjectType::Chandle
                    })
                    .map(IrChandleExpr::Read));
            }
        }
        Ok(None)
    }

    fn class_field_layout(
        &self,
        field: NodeId,
    ) -> Option<(usize, usize, &crate::sim::ir::IrClassField)> {
        let (class, index) = self.class_fields.get(&field).copied()?;
        Some((
            class,
            index,
            self.model.classes.get(class)?.fields.get(index)?,
        ))
    }

    fn class_field_value_shape(&self, field: NodeId) -> Result<(u32, bool, bool), String> {
        match self
            .class_field_layout(field)
            .map(|(_, _, layout)| layout.ty)
        {
            Some(IrClassFieldType::Real { .. }) => Ok((0, false, false)),
            Some(IrClassFieldType::Packed {
                width,
                signed,
                two_state,
            }) => Ok((width, signed, two_state)),
            _ => Err(format!(
                "class property `{}` is not packed or real storage",
                self.node(field).name
            )),
        }
    }

    /// Packed instance property `node` names, possibly through a handle,
    /// as fixed-value storage: its read, its whole target, its type and the
    /// member names selected after it (`n.ps.a`), so member, bit and part
    /// selections project into the property (SIM-011).
    #[allow(clippy::type_complexity)]
    pub(in super::super) fn class_field_cell(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<(IrExpr, IrLhs, TypeDescriptor, Vec<String>)>, String> {
        let (field, members) = match self.kind(node) {
            NodeKind::Expr(ExprKind::Ref {
                target: Some(target),
            }) if self.class_fields.contains_key(target) => (*target, Vec::new()),
            // A bare declaration has only the implicit `this` receiver.
            NodeKind::Var { .. }
                if self.class_fields.contains_key(&node)
                    && (self.class_init_receiver.is_some() || self.method_receiver().is_some()) =>
            {
                (node, Vec::new())
            }
            NodeKind::Expr(ExprKind::HierPath { parts, refs }) => {
                let Some(field) = self
                    .class_field_target(node)
                    .filter(|field| self.class_fields.contains_key(field))
                else {
                    return Ok(None);
                };
                let Some(end) = refs.iter().rposition(|reference| *reference == Some(field)) else {
                    return Ok(None);
                };
                (field, parts[end + 1..].to_vec())
            }
            _ => return Ok(None),
        };
        let Some((class, index, layout)) = self.class_field_layout(field) else {
            return Ok(None);
        };
        let IrClassFieldType::Packed {
            width,
            signed,
            two_state,
        } = layout.ty
        else {
            return Ok(None);
        };
        let Some(descriptor) = self.query_descriptor(field).cloned() else {
            return Ok(None);
        };
        let receiver = self.class_receiver_for(path, node, field)?;
        let name = self.native_access_symbol(
            receiver,
            crate::sim::ir::IrNativeAccessKind::ClassField {
                class,
                field: index,
            },
        );
        // Inside a constraint a random variable reads its solver value.
        let read = self
            .random_field_placeholder(node, field)
            .unwrap_or_else(|| {
                IrExpr::new(IrExprKind::LocalRead(name.clone()), width, signed, None)
            });
        Ok(Some((
            read,
            IrLhs::WholeRef {
                addr: format!("&{name}"),
                width,
                signed,
                two_state,
                shortreal: false,
            },
            descriptor,
            members,
        )))
    }

    pub(in super::super) fn node_contains_super_constructor(&self, root: NodeId) -> bool {
        let mut pending = vec![root];
        let mut visited = IdSet::new();
        while let Some(node) = pending.pop() {
            if !visited.insert(node) {
                continue;
            }
            if matches!(
                self.kind(node),
                NodeKind::Expr(ExprKind::NewClass {
                    is_super_class: true,
                    ..
                })
            ) {
                return true;
            }
            pending.extend(self.node(node).children.iter().copied());
        }
        false
    }

    pub(in super::super) fn class_constructor(&self, class: NodeId) -> Option<NodeId> {
        self.class_method_nodes(class).into_iter().find(|child| {
            matches!(
                self.kind(*child),
                NodeKind::FuncTask {
                    is_constructor: true,
                    ..
                }
            )
        })
    }

    pub(in super::super) fn class_field_expr(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrExpr>, String> {
        let Some(field) = self.class_field_target(node) else {
            return self.native_leaf_expr(path, node);
        };
        if matches!(self.kind(field), NodeKind::Var { ty } if is_handle_kind(&ty.kind) || ty.kind == "string")
        {
            return Ok(None);
        }
        let Some((class, index, _)) = self.class_field_layout(field) else {
            return Ok(None);
        };
        let (width, signed, _) = self.class_field_value_shape(field)?;
        let receiver = self.class_receiver_for(path, node, field)?;
        let name = self.native_access_symbol(
            receiver,
            crate::sim::ir::IrNativeAccessKind::ClassField {
                class,
                field: index,
            },
        );
        Ok(Some(IrExpr::new(
            IrExprKind::LocalRead(name),
            width,
            signed,
            None,
        )))
    }

    pub(in super::super) fn class_field_lhs(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrLhs>, String> {
        let Some(field) = self.class_field_target(node) else {
            return self.native_leaf_target(path, node);
        };
        if matches!(self.kind(field), NodeKind::Var { ty } if is_handle_kind(&ty.kind) || ty.kind == "string")
        {
            return Ok(None);
        }
        // A member selected after the property (`n.ps.a`) is a fixed-value
        // projection, not the whole property.
        if let NodeKind::Expr(ExprKind::HierPath { refs, .. }) = self.kind(node) {
            if refs.last().copied().flatten() != Some(field) {
                return Ok(None);
            }
        }
        let Some((class, index, layout)) = self.class_field_layout(field) else {
            return Ok(None);
        };
        let shortreal = matches!(layout.ty, IrClassFieldType::Real { shortreal: true });
        let (width, signed, two_state) = self.class_field_value_shape(field)?;
        let receiver = self.class_receiver_for(path, node, field)?;
        let name = self.native_access_symbol(
            receiver,
            crate::sim::ir::IrNativeAccessKind::ClassField {
                class,
                field: index,
            },
        );
        Ok(Some(IrLhs::WholeRef {
            addr: format!("&{name}"),
            width,
            signed,
            two_state,
            shortreal,
        }))
    }

    pub(super) fn class_field_chandle_lvalue(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<String>, String> {
        let Some(field) = self.class_field_target(node) else {
            return self.native_object_leaf(path, node, false);
        };
        // Covergroup arguments (`FuncArg`) are fields of the covergroup
        // object (SIM-044).
        if !matches!(
            self.kind(field),
            NodeKind::Var { ty } | NodeKind::FuncArg { ty, .. } if is_handle_kind(&ty.kind)
        ) {
            return Ok(None);
        }
        let Some((class, index, _)) = self.class_field_layout(field) else {
            return Ok(None);
        };
        let receiver = self.class_receiver_for(path, node, field)?;
        Ok(Some(self.native_access_symbol(
            receiver,
            crate::sim::ir::IrNativeAccessKind::ClassField {
                class,
                field: index,
            },
        )))
    }

    pub(in super::super) fn class_field_string_lvalue(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<String>, String> {
        let Some(field) = self.class_field_target(node) else {
            return self.native_object_leaf(path, node, true);
        };
        if !matches!(
            self.kind(field),
            NodeKind::Var { ty } | NodeKind::FuncArg { ty, .. } if ty.kind == "string"
        ) {
            return Ok(None);
        }
        let Some((class, index, _)) = self.class_field_layout(field) else {
            return Ok(None);
        };
        let receiver = self.class_receiver_for(path, node, field)?;
        Ok(Some(self.native_access_symbol(
            receiver,
            crate::sim::ir::IrNativeAccessKind::ClassField {
                class,
                field: index,
            },
        )))
    }

    pub(super) fn lower_new_class(
        &mut self,
        path: &str,
        node: NodeId,
        class_name: Option<&str>,
        class_type: Option<crate::core::db::TypeId>,
        constructor: Option<NodeId>,
        is_super_class: bool,
    ) -> Result<IrChandleExpr, String> {
        if is_super_class {
            return self
                .method_receiver()
                .or_else(|| self.class_init_receiver.clone())
                .ok_or_else(|| format!("super constructor has no receiver in `{path}"));
        }
        if class_name == Some("semaphore") {
            let args = constructor
                .map(|constructor| self.call_argument_nodes(constructor))
                .unwrap_or_default();
            let keys = match args.as_slice() {
                [] => lhs_integer_expr(0),
                [value] => self.semaphore_key_argument(path, *value)?,
                _ => {
                    return Err(format!(
                        "semaphore constructor takes zero or one key-count argument in `{path}`"
                    ))
                }
            };
            return Ok(IrChandleExpr::SemaphoreNew(Box::new(keys)));
        }
        let name = class_name.unwrap_or("<specialized class>");
        let class_node = class_type
            .and_then(|type_id| self.db.class_for_type(type_id))
            .or_else(|| {
                self.db
                    .classes()
                    .iter()
                    .find(|class| self.node(**class).name == name)
                    .copied()
            });
        let class_node = class_node
            .ok_or_else(|| format!("class `{name}` has no captured layout in `{path}"))?;
        if let Some(metadata) = self.db.class_metadata(class_node) {
            if metadata.is_abstract || metadata.is_interface {
                return Err(format!(
                    "cannot construct {} class `{name}` in `{path}`",
                    if metadata.is_interface {
                        "interface"
                    } else {
                        "abstract"
                    }
                ));
            }
        }
        let class = self
            .class_nodes
            .get(&class_node)
            .copied()
            .ok_or_else(|| format!("class `{name}` has no captured layout in `{path}`"))?;
        // Actual arguments remain in the caller's environment. Each constructor
        // initializes its own layer after calling super; allocation initializes no
        // language properties ahead of that sequence.
        let object_name = format!("_llg_obj_{}", node.index());
        let receiver = IrChandleExpr::LocalRead(object_name.clone());
        let mut body = Vec::new();
        if let Some(constructor) = constructor {
            let (name, callee) = match self.kind(constructor) {
                NodeKind::FuncCall { name, callee, .. } => (name.clone(), *callee),
                _ => return Err("class constructor edge does not name a function call".to_owned()),
            };
            let mut call = self.lower_func_call_expr(path, constructor, &name, callee)?;
            if let Some(call) = Self::record_staged_call_mut(&mut call) {
                call.receiver = Some(receiver);
                call.virtual_dispatch = false;
            }
            body.push(IrStmt::PlusArg(call));
        } else {
            body = self.lower_implicit_class_construction(path, class_node, receiver)?;
        }
        let index = self.model.class_allocations.len();
        self.model
            .class_allocations
            .push(crate::sim::ir::IrClassAllocation {
                class,
                local: object_name,
                body,
                function: self.cur_fn_ir,
            });
        Ok(IrChandleExpr::Construct(index))
    }

    /// Shallow copy `new h` (SV 8.11) of the source expression's class type.
    /// A null source is a run-time error at the copy's site, like a property
    /// access. Built-in classes have no property layout to copy.
    pub(super) fn lower_class_copy(
        &mut self,
        path: &str,
        node: NodeId,
        source: NodeId,
        class_type: Option<crate::core::db::TypeId>,
    ) -> Result<IrChandleExpr, String> {
        let class = class_type
            .and_then(|type_id| self.db.class_for_type(type_id))
            .and_then(|class_node| self.class_nodes.get(&class_node).copied())
            .ok_or_else(|| {
                format!(
                    "shallow copy of a built-in or unlayouted class handle `{}` is not supported in `{path}`",
                    self.node(source).name
                )
            })?;
        let handle = self.lower_chandle(path, source)?;
        Ok(IrChandleExpr::CopyClass {
            class,
            source: Box::new(self.required_handle(handle, "class copy", path, node)),
        })
    }

    /// Property defaults belong to the new instance, not an enclosing factory
    /// method. Only fields declared by this inheritance layer are initialized.
    pub(in super::super) fn lower_class_initializers(
        &mut self,
        path: &str,
        class_node: NodeId,
        receiver: IrChandleExpr,
    ) -> Result<Vec<IrStmt>, String> {
        let previous = self.class_init_receiver.replace(receiver.clone());
        let result = (|| {
            let class = self.class_nodes[&class_node];
            let mut fields = self
                .class_fields
                .unordered()
                .filter(|(_, (owner, _))| *owner == class)
                .map(|(node, (_, index))| (*node, *index))
                .collect::<Vec<_>>();
            // Container properties of this layer with an initializer, by
            // their declaration: they initialize in field order with the rest.
            let containers = self
                .container_globals
                .unordered()
                .filter_map(|(node, info)| {
                    let storage = &self.model.containers[info.ir];
                    match storage.class_field {
                        Some((owner, index)) if owner == class && storage.receiver.is_none() => {
                            Some((*node, index, info.ir))
                        }
                        _ => None,
                    }
                })
                .filter(|(node, _, _)| {
                    self.db
                        .array_meta(*node)
                        .is_some_and(|meta| meta.initializer().is_some())
                })
                .collect::<Vec<_>>();
            fields.extend(containers.iter().map(|(node, index, _)| (*node, *index)));
            // Native record properties of this layer with an initializer.
            let natives = self
                .class_native_fields
                .iter()
                .filter_map(|(node, value)| {
                    let (owner, index) = self.model.native_values[*value].class_field?;
                    (owner == class && self.db.var_initializer(*node).is_some())
                        .then_some((*node, index, *value))
                })
                .collect::<Vec<_>>();
            fields.extend(natives.iter().map(|(node, index, _)| (*node, *index)));
            fields.sort_by_key(|(_, index)| *index);
            let mut statements = Vec::new();
            for (node, index) in fields {
                if let Some((_, _, value)) = natives
                    .iter()
                    .find(|(declaration, _, _)| *declaration == node)
                {
                    let initializer = self
                        .db
                        .var_initializer(node)
                        .ok_or_else(|| "class record initializer disappeared".to_owned())?;
                    // The new object's value, bound while its initializer lowers.
                    let alias = self.class_native_alias(*value, receiver.clone());
                    let previous = self.native_roots.insert(node, alias);
                    let lowered = self.lower_native_value_assignment(
                        path,
                        node,
                        initializer,
                        false,
                        Operation::Assignment,
                    );
                    match previous {
                        Some(previous) => self.native_roots.insert(node, previous),
                        None => self.native_roots.remove(&node),
                    };
                    statements
                        .push(lowered?.ok_or("class record initializer has no record assignment")?);
                    continue;
                }
                if let Some((_, _, container)) = containers
                    .iter()
                    .find(|(declaration, _, _)| *declaration == node)
                {
                    let initializer = self
                        .db
                        .array_meta(node)
                        .and_then(|meta| meta.initializer())
                        .ok_or_else(|| "class container initializer disappeared".to_owned())?;
                    let alias = self.class_container_alias(*container, receiver.clone());
                    statements.push(self.lower_container_into(path, node, alias, initializer)?);
                    continue;
                }
                let field = self.model.classes[class].fields[index].clone();
                let target = self.native_access_symbol(
                    receiver.clone(),
                    crate::sim::ir::IrNativeAccessKind::ClassField {
                        class,
                        field: index,
                    },
                );
                let initializer = self.db.var_initializer(node);
                match field.ty {
                    IrClassFieldType::Packed {
                        width,
                        signed,
                        two_state,
                    } => {
                        let value = if let Some(initializer) = initializer {
                            let value = self.lower_expr(path, initializer)?;
                            ir_to_storage(value, width, signed, two_state)?
                        } else if let Some(default) = self.fixed_default_literal(node) {
                            // An unpacked record image keeps its two-state
                            // leaves at zero (SV 6.8, Table 6-7).
                            IrExpr::new(
                                IrExprKind::Const(default.clone()),
                                default.width,
                                default.signed,
                                default.fill,
                            )
                        } else {
                            IrExpr::new(
                                IrExprKind::Fill(if two_state { 0 } else { 2 }),
                                width,
                                signed,
                                None,
                            )
                        };
                        statements.push(IrStmt::Assign {
                            lhs: IrLhs::WholeRef {
                                addr: format!("&{target}"),
                                width,
                                signed,
                                two_state,
                                shortreal: false,
                            },
                            rhs: value,
                            nba: false,
                        });
                    }
                    IrClassFieldType::Real { shortreal } => {
                        let value = initializer
                            .map(|node| self.lower_expr(path, node))
                            .transpose()?
                            .unwrap_or_else(|| {
                                // Real expressions are signed, as the
                                // constant folder's real results are.
                                IrExpr::new(
                                    IrExprKind::CastToReal {
                                        a: Box::new(lhs_integer_expr(0)),
                                        shortreal,
                                    },
                                    0,
                                    true,
                                    None,
                                )
                            });
                        statements.push(IrStmt::Assign {
                            lhs: IrLhs::WholeRef {
                                addr: format!("&{target}"),
                                width: 0,
                                signed: false,
                                two_state: false,
                                shortreal,
                            },
                            rhs: IrExpr::new(
                                IrExprKind::CastToReal {
                                    a: Box::new(value),
                                    shortreal,
                                },
                                0,
                                true,
                                None,
                            ),
                            nba: false,
                        });
                    }
                    IrClassFieldType::String => {
                        if let Some(initializer) = initializer {
                            let value = self.lower_string(path, initializer)?;
                            statements.push(IrStmt::Object(Box::new(
                                IrObjectStmt::StringAssignLocal(target, value),
                            )));
                        }
                    }
                    IrClassFieldType::Chandle => {
                        if let Some(initializer) = initializer {
                            let value = if field.event {
                                self.lower_event_source(path, initializer)?
                                    .map_or(IrChandleExpr::Null, |source| {
                                        IrChandleExpr::EventObject(Box::new(source))
                                    })
                            } else {
                                self.lower_chandle(path, initializer)?
                            };
                            statements.push(IrStmt::Object(Box::new(
                                IrObjectStmt::ChandleAssignLocal(target, value),
                            )));
                        }
                    }
                }
            }
            Ok(statements)
        })();
        self.class_init_receiver = previous;
        result
    }

    /// An implicit constructor still performs every inherited construction layer.
    pub(in super::super) fn lower_implicit_class_construction(
        &mut self,
        path: &str,
        class: NodeId,
        receiver: IrChandleExpr,
    ) -> Result<Vec<IrStmt>, String> {
        let mut statements = self.lower_class_base_construction(path, class, receiver.clone())?;
        statements.extend(self.lower_class_initializers(path, class, receiver)?);
        Ok(statements)
    }

    pub(in super::super) fn lower_class_base_construction(
        &mut self,
        path: &str,
        class: NodeId,
        receiver: IrChandleExpr,
    ) -> Result<Vec<IrStmt>, String> {
        self.check_stack(class)?;
        let Some(metadata) = self.db.class_metadata(class) else {
            return Ok(Vec::new());
        };
        let Some(base) = metadata.base else {
            return Ok(Vec::new());
        };
        let captured_call = metadata.base_constructor;
        let constructor = captured_call
            .and_then(|call| match self.kind(call) {
                NodeKind::FuncCall { callee, .. } => *callee,
                _ => None,
            })
            .or_else(|| self.class_constructor(base));
        if let Some(constructor) = constructor {
            let mut call = if let Some(call) = captured_call {
                self.lower_func_call_expr(path, call, "new", Some(constructor))?
            } else {
                self.lower_func_call_expr_with_args(path, class, "new", Some(constructor), &[])?
            };
            if let Some(call) = Self::record_staged_call_mut(&mut call) {
                call.receiver = Some(receiver);
                call.virtual_dispatch = false;
            }
            Ok(vec![IrStmt::PlusArg(call)])
        } else {
            self.lower_implicit_class_construction(path, base, receiver)
        }
    }
}
