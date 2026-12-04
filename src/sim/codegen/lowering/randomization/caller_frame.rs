//! The caller storage an inline-constraint randomize feed borrows.
//!
//! The feed of `obj.randomize() with { ... }` is lowered in its caller's
//! lexical context (IEEE 1800-2009 18.7: unqualified names the object's class
//! does not declare, and `local::` names, are the caller's), so its body
//! names caller storage exactly as the caller's code at the call would. The
//! caller's automatic storage the inline block names becomes one
//! [`IrCapture`] per binding the body reads it through, each
//! [`StorageOwnership::Borrowed`]: the call passes its address and the feed
//! reads it in place. Static storage needs no capture (the feed reads it by
//! name), nor do class properties (read through the object or the caller's
//! `this`, which the feed receives as its receiver).

use super::*;
use crate::sim::ir::{IrCallerFrame, StorageKind, StorageLifetime, StorageOwnership, StorageRef};

impl Codegen<'_> {
    /// The caller frame of the feed of inline-constraint call `node`:
    /// the object handle `object` the call declared, then what the inline
    /// block `inline` names, in declaration order.
    pub(super) fn rand_caller_frame(
        &mut self,
        path: &str,
        node: NodeId,
        inline: NodeId,
        object: &str,
    ) -> Result<IrCallerFrame, String> {
        let frame = self.new_frame_id()?;
        let mut sources = vec![(
            StorageKind::Opaque,
            IrExpr::new(IrExprKind::LocalRead(object.to_owned()), 0, false, None),
        )];
        for (target, reference) in self.inline_constraint_targets(inline) {
            for source in self.rand_capture_sources(target, reference).map_err(|error| {
                self.rand_error(
                    node,
                    path,
                    &format!(
                        "inline constraint names `{}`, which the randomize feed cannot borrow: {error}",
                        self.node(target).name
                    ),
                )
            })? {
                if !sources.contains(&source) {
                    sources.push(source);
                }
            }
        }
        let captures = sources
            .into_iter()
            .enumerate()
            .map(|(slot, (kind, initial))| {
                IrCapture::new(
                    StorageRef::new(
                        frame,
                        slot as u32,
                        StorageLifetime::Automatic,
                        StorageOwnership::Borrowed,
                    )
                    .with_kind(kind),
                    initial,
                )
            })
            .collect();
        Ok(IrCallerFrame::new(self.cur_fn_ir, captures))
    }

    /// The declarations outside inline block `inline` that its references
    /// name, each with its first reference, in declaration order (the order
    /// of the feed's parameters).
    fn inline_constraint_targets(&self, inline: NodeId) -> Vec<(NodeId, NodeId)> {
        let mut targets = Vec::new();
        let mut pending = vec![inline];
        while let Some(node) = pending.pop() {
            let target = match self.kind(node) {
                NodeKind::Expr(ExprKind::Ref {
                    target: Some(target),
                }) => Some(*target),
                // A path's root names the storage (`s.b`, `h.m`); its other
                // parts are members.
                NodeKind::Expr(ExprKind::HierPath { refs, .. }) => refs.first().copied().flatten(),
                _ => None,
            };
            if let Some(target) = target.filter(|target| !self.node_is_within(*target, inline)) {
                targets.push((target, node));
            }
            pending.extend(self.db.walk_children(node));
        }
        targets.sort_by_key(|(target, reference)| (target.index(), reference.index()));
        targets.dedup_by_key(|(target, _)| *target);
        targets
    }

    /// How the feed body reads caller declaration `target`: the bindings to
    /// borrow, as a capture kind and the caller-side name. Empty for storage
    /// the feed reaches without a capture (static storage, class properties,
    /// declarations that are not variables).
    fn rand_capture_sources(
        &self,
        target: NodeId,
        reference: NodeId,
    ) -> Result<Vec<(StorageKind, IrExpr)>, String> {
        if !matches!(
            self.kind(target),
            NodeKind::Var { .. } | NodeKind::Array { .. } | NodeKind::FuncArg { .. }
        ) {
            return Ok(Vec::new());
        }
        // Class properties are read through the object or `this`.
        if self
            .node(target)
            .parent
            .is_some_and(|parent| self.class_nodes.contains_key(&parent))
        {
            return Ok(Vec::new());
        }
        // Static variables (module, package, static locals) are model
        // storage, which the feed reads by name.
        if matches!(
            self.kind(target),
            NodeKind::Var { .. } | NodeKind::Array { .. }
        ) && self.db.variable_lifetime(target) == VariableLifetime::Static
            && self.capture_binding(target).is_none()
        {
            return Ok(Vec::new());
        }
        let local = |kind: StorageKind, name: String, width: u32, signed: bool| {
            (
                kind,
                IrExpr::new(IrExprKind::LocalRead(name), width, signed, None),
            )
        };
        // Containers and records are bound by their storage index, whatever
        // declared them (a local, a formal or a fork branch's capture).
        if let Some(container) = self.container_globals.get(&target).map(|info| info.ir) {
            if !self.model.containers[container].activation {
                return Ok(Vec::new());
            }
            return Ok(vec![local(
                StorageKind::Container,
                crate::sim::ir::shared_container_capture_name(container),
                0,
                false,
            )]);
        }
        if let Some(value) = self.native_roots.get(&target).copied() {
            if !self.model.native_values[value].activation {
                return Ok(Vec::new());
            }
            return Ok(vec![local(
                StorageKind::Native,
                crate::sim::ir::shared_native_capture_name(value),
                0,
                false,
            )]);
        }
        if let Some(array) = self.array_globals.get(&target).map(|info| info.ir) {
            if self.model.arrays[array].bound {
                return Err("its interface view cannot be borrowed".to_owned());
            }
            if !self.model.arrays[array].activation {
                return Ok(Vec::new());
            }
            return Ok(vec![local(
                StorageKind::Array,
                crate::sim::ir::fixed_array_capture_name(array),
                0,
                false,
            )]);
        }
        if let Some(sources) = self.formal_capture_sources(target)? {
            return Ok(sources);
        }
        if let Some(function) = &self.func {
            if self.capture_binding(target).is_none() {
                if let Some(IrChandleExpr::LocalRead(name)) = function.chandle_read.get(&target) {
                    return Ok(vec![local(StorageKind::Opaque, name.clone(), 0, false)]);
                }
                if let Some(crate::sim::ir::IrStringExpr::LocalRead(name)) =
                    function.string_read.get(&target)
                {
                    return Ok(vec![local(StorageKind::String, name.clone(), 0, false)]);
                }
            }
        }
        // A process string is named lexically, as its reads resolve it.
        if let Some((_, name)) = self.lexical_proc_string_local(reference) {
            return Ok(vec![local(StorageKind::String, name.to_owned(), 0, false)]);
        }
        let Some(source) = self.capture_source(target) else {
            // A string or handle a process keeps as model storage (one
            // activation) is read by name.
            if self.object_globals.contains_key(&target) {
                return Ok(Vec::new());
            }
            return Err("no automatic binding".to_owned());
        };
        if source.info.static_signal.is_some() || source.lifetime == StorageLifetime::Static {
            return Ok(Vec::new());
        }
        let IrExprKind::LocalRead(name) = source.initial.kind() else {
            return Err("its binding is not a local".to_owned());
        };
        let kind = match source.kind {
            // A fork branch's copied handle keeps its source local's name.
            StorageKind::Opaque | StorageKind::String | StorageKind::Packed | StorageKind::Real => {
                source.kind
            }
            StorageKind::Container
            | StorageKind::Native
            | StorageKind::Array
            | StorageKind::Event => return Err("its storage kind cannot be borrowed".to_owned()),
        };
        Ok(vec![local(
            kind,
            name.clone(),
            source.initial.width,
            source.initial.signed,
        )])
    }

    /// The bindings of formal `target` of the enclosing subroutine that the
    /// feed body reads: `Some(empty)` for static formal storage, `None` when
    /// `target` is not such a formal or is bound as a local (a fork-shared
    /// formal, a by-value handle an evaluator copies).
    fn formal_capture_sources(
        &self,
        target: NodeId,
    ) -> Result<Option<Vec<(StorageKind, IrExpr)>>, String> {
        if !matches!(self.kind(target), NodeKind::FuncArg { .. })
            || self.capture_binding(target).is_some()
        {
            return Ok(None);
        }
        let Some(function) = &self.func else {
            return Ok(None);
        };
        let index = match (
            function.arg_ir.get(&target).map(IrExpr::kind),
            function.string_read.get(&target),
            function.chandle_read.get(&target),
        ) {
            (Some(IrExprKind::FormalRead(index)), _, _)
            | (_, Some(crate::sim::ir::IrStringExpr::FormalRead(index)), _)
            | (_, _, Some(IrChandleExpr::FormalRead(index))) => *index,
            (Some(IrExprKind::SigRead(_)), _, _) | (_, _, Some(IrChandleExpr::Read(_))) => {
                return Ok(Some(Vec::new()))
            }
            (_, Some(crate::sim::ir::IrStringExpr::Read(_)), _) => return Ok(Some(Vec::new())),
            _ => return Ok(None),
        };
        let formal = self
            .cur_fn_ir
            .and_then(|function| self.model.funcs.get(function))
            .and_then(|function| function.formals.get(index))
            .ok_or_else(|| "its formal is not in the enclosing subroutine".to_owned())?;
        // An address formal (output, inout or `ref`) passes its parameters
        // on; an input is the activation's own copy, bound as `a<index>`.
        if formal.is_address() {
            return Ok(Some(vec![(
                StorageKind::Opaque,
                IrExpr::new(IrExprKind::FormalRead(index), 0, false, None),
            )]));
        }
        let name = format!("a{index}");
        let source = if formal.chandle {
            (
                StorageKind::Opaque,
                IrExpr::new(IrExprKind::LocalRead(name), 0, false, None),
            )
        } else if formal.string {
            (
                StorageKind::String,
                IrExpr::new(IrExprKind::LocalRead(name), 0, false, None),
            )
        } else if formal.real {
            (
                StorageKind::Real,
                IrExpr::new(IrExprKind::LocalRead(name), 0, false, None),
            )
        } else if formal.event
            || formal.container.is_some()
            || formal.native_value.is_some()
            || formal.fixed_array.is_some()
            || formal.real_array.is_some()
        {
            return Err("its input formal kind has no borrowed binding".to_owned());
        } else {
            (
                StorageKind::Packed,
                IrExpr::new(
                    IrExprKind::LocalRead(name),
                    formal.width,
                    formal.signed,
                    None,
                ),
            )
        };
        Ok(Some(vec![source]))
    }
}
