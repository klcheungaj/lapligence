//! Handles.

use super::*;
use crate::sim::codegen::lowering::collection::CallElementCopies;
use crate::sim::ir::{IrContainerElement, IrElementRef, IrElementRefKind, IrElementRoot};

impl Codegen<'_> {
    /// Resolve a chandle lvalue to its native pointer identity and its
    /// caller-owned pointer slot. The address is never an integer encoding.
    pub(in super::super) fn lower_chandle_lvalue(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<(ChandleTarget, IrChandleExpr), String> {
        let read = self.lower_chandle(path, node)?;
        let target = self
            .chandle_slot(path, node)?
            .ok_or("chandle output/ref actual must be a named chandle lvalue")?;
        Ok((target, read))
    }

    /// The pointer slot of a handle lvalue that has one. An element of an
    /// unpacked array or container has none: it is written through the
    /// assignment family of its storage.
    pub(in super::super) fn chandle_slot(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<ChandleTarget>, String> {
        if let Some(address) = self.class_field_chandle_lvalue(path, node)? {
            return Ok(Some(ChandleTarget::Local(address)));
        }
        let target = match self.kind(node) {
            NodeKind::Expr(ExprKind::Ref { target }) => *target,
            _ => Some(node),
        };
        let mapped = self.func.as_ref().and_then(|function| {
            target
                .and_then(|target| function.chandle_write.get(&target).cloned())
                .or_else(|| {
                    matches!(
                        self.kind(node),
                        NodeKind::Expr(ExprKind::Ref { target: None })
                    )
                    .then(|| {
                        function
                            .chandle_write
                            .iter()
                            .find(|(target, _)| self.node(**target).name == self.node(node).name)
                            .map(|(_, target)| target.clone())
                    })
                    .flatten()
                })
        });
        if let Some(target) = mapped {
            return Ok(Some(target));
        }
        if let Some(target) = target.and_then(|target| {
            self.proc_mailbox_local_name(target)
                .map(|name| ChandleTarget::Local(name.to_owned()))
        }) {
            return Ok(Some(target));
        }
        if let Some(index) = target.and_then(|target| {
            self.proc_mailbox_static_objects
                .get(&(self.inst, target))
                .copied()
        }) {
            return Ok(Some(ChandleTarget::Object(index)));
        }
        if let Some((_, name)) = self.lexical_proc_mailbox_local(node) {
            return Ok(Some(ChandleTarget::Local(name.to_owned())));
        }
        if let Some(index) = self.object_of(path, node) {
            if matches!(
                self.model.objects[index].ty,
                IrObjectType::Chandle | IrObjectType::Semaphore
            ) {
                return Ok(Some(ChandleTarget::Object(index)));
            }
        }
        if let Some(target) = self.semaphore_lvalue_target(path, node)? {
            return Ok(Some(target));
        }
        Ok(None)
    }

    /// Resolve a procedural semaphore's pointer slot for assignments and
    /// output/ref actuals. Procedural automatic storage is emitted as a C
    /// local, while static storage is represented by a runtime-owned object.
    pub(super) fn semaphore_lvalue_target(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<ChandleTarget>, String> {
        let target = match self.kind(node) {
            NodeKind::Expr(ExprKind::Ref { target }) => *target,
            _ => Some(node),
        };
        if let Some(name) = target.and_then(|target| self.proc_semaphore_local_name(target)) {
            return Ok(Some(ChandleTarget::Local(name.to_owned())));
        }
        let declaration = self.lexical_proc_semaphore_decl(node).or_else(|| {
            target.filter(|target| {
                matches!(
                    self.kind(*target),
                    NodeKind::Var { ty }
                        if ty.kind == "class"
                            && ty.type_name.as_deref() == Some("semaphore")
                )
            })
        });
        let Some(declaration) = declaration else {
            return Ok(None);
        };
        // A module or package semaphore is collected model storage; writing
        // it must not allocate a second procedural object for the same
        // declaration (reads already resolve through `object_of`).
        if let Some(index) = self
            .object_of(path, node)
            .filter(|index| self.model.objects[*index].ty == IrObjectType::Semaphore)
        {
            return Ok(Some(ChandleTarget::Object(index)));
        }
        if let Some(name) = self.proc_semaphore_local_name(declaration) {
            return Ok(Some(ChandleTarget::Local(name.to_owned())));
        }
        if self.db.variable_lifetime(declaration) == VariableLifetime::Static {
            return Ok(Some(ChandleTarget::Object(
                self.collect_semaphore_static_object(path, declaration)?,
            )));
        }
        Ok(None)
    }

    /// Copy-out of an output or inout handle formal whose actual is an
    /// element of a container of handles (SV 13.3): a caller temporary that
    /// the callee writes, and the element store after the call. The store
    /// selects the element when it runs, after the callee returns (decision
    /// S13-D1). Returns the statements before the call, the temporary's
    /// address and the store, or `None` when `node` names no such element.
    pub(in super::super) fn handle_element_copy_out(
        &mut self,
        path: &str,
        node: NodeId,
        copy_in: bool,
        temporary: &str,
    ) -> Result<Option<(Vec<IrStmt>, String, IrStmt)>, String> {
        let selected = self
            .element_select(node)
            .map(|(container, index)| (container.ir, index));
        let Some((container, index)) = selected else {
            return Ok(None);
        };
        if !self.model.containers[container].element.is_handle() {
            return Ok(None);
        }
        let mut before = Vec::new();
        let store = match self.model.containers[container].kind {
            IrContainerKind::Associative {
                key: IrAssocKey::String,
            } => IrContainerStmt::SetStringChandle {
                container,
                key: self.lower_string(path, index)?,
                value: IrChandleExpr::LocalRead(temporary.to_owned()),
            },
            _ => IrContainerStmt::SetChandleValue {
                container,
                index: self.lower_container_top_index(path, container, index)?,
                value: IrChandleExpr::LocalRead(temporary.to_owned()),
            },
        };
        let initial = if copy_in {
            Some(self.lower_chandle(path, node)?)
        } else {
            None
        };
        before.push(IrStmt::Object(Box::new(IrObjectStmt::ChandleDeclareLocal(
            temporary.to_owned(),
            initial,
        ))));
        Ok(Some((
            before,
            format!("&{temporary}"),
            IrStmt::Container(Box::new(store)),
        )))
    }

    /// An element of string storage bound through a caller temporary whose
    /// value is stored after the callee returns, like
    /// [`Self::handle_element_copy_out`]: an element of a queue, dynamic or
    /// associative array, or of one nested in such an element (`sq[k][i]`).
    /// The store locates the element again when it runs (SV 13.5.2).
    pub(in super::super) fn string_element_copy_out(
        &mut self,
        path: &str,
        node: NodeId,
        copy_in: bool,
        temporary: &str,
    ) -> Result<Option<(Vec<IrStmt>, String, IrStmt)>, String> {
        let operand = self.string_actual_operand(node);
        if self.copied_out_nested_element(operand) {
            return self
                .copied_nested_string_element(path, node, copy_in, temporary)
                .map(Some);
        }
        let Some(store) = self.string_element_store(path, operand, temporary)? else {
            return Ok(None);
        };
        let init = copy_in.then(|| self.lower_string(path, node)).transpose()?;
        Ok(Some((
            vec![IrStmt::DeclString {
                name: temporary.to_owned(),
                init,
            }],
            format!("&{temporary}"),
            store,
        )))
    }

    /// [`Self::string_element_copy_out`] of a string element below an array
    /// nested in a container element: an inout's copy-in binds the levels it
    /// crosses where it reads the element, and the store binds them again,
    /// as an assignment target, where it runs (decision EO-D3).
    fn copied_nested_string_element(
        &mut self,
        path: &str,
        node: NodeId,
        copy_in: bool,
        temporary: &str,
    ) -> Result<(Vec<IrStmt>, String, IrStmt), String> {
        let operand = self.string_actual_operand(node);
        let mut prelude = vec![IrStmt::DeclString {
            name: temporary.to_owned(),
            init: None,
        }];
        if copy_in {
            let staged = self.stage_copied_element(path, operand, false)?;
            let read = self.lower_string(path, node);
            let mut statements = match staged {
                Some((mut before, mut after)) => {
                    self.end_element_member_staging();
                    before.append(&mut after);
                    before
                }
                None => Vec::new(),
            };
            statements.push(IrStmt::Object(Box::new(IrObjectStmt::StringAssignLocal(
                temporary.to_owned(),
                read?,
            ))));
            prelude.push(IrStmt::Block(statements));
        }
        let staged = self.stage_copied_element(path, operand, true)?;
        let store = self.string_element_store(path, operand, temporary);
        let (mut statements, publish) = match staged {
            Some(staged) => {
                self.end_element_member_staging();
                staged
            }
            None => Default::default(),
        };
        let store = store?.ok_or_else(|| {
            format!(
                "output or inout actual `{}` in `{path}` does not select a string element of a nested array",
                self.message_text(operand, "this actual")
            )
        })?;
        statements.push(store);
        statements.extend(publish);
        Ok((prelude, format!("&{temporary}"), IrStmt::Block(statements)))
    }

    /// The store of string local `temporary` into the string element `node`
    /// selects, located when it runs: an element of a queue, dynamic or
    /// associative array, or of one nested in such an element by its index
    /// path, as an assignment to it is. `None` for other operands.
    fn string_element_store(
        &mut self,
        path: &str,
        node: NodeId,
        temporary: &str,
    ) -> Result<Option<IrStmt>, String> {
        let value = IrStringExpr::LocalRead(temporary.to_owned());
        if let Some((container, index)) = self
            .element_select(node)
            .map(|(container, index)| (container.ir, index))
        {
            if !self.model.containers[container].element.is_string() {
                return Ok(None);
            }
            let store = match self.model.containers[container].kind {
                IrContainerKind::Associative {
                    key: IrAssocKey::String,
                } => IrContainerStmt::SetStringString {
                    container,
                    key: self.lower_string(path, index)?,
                    value,
                },
                _ => IrContainerStmt::SetStringValue {
                    container,
                    index: self.lower_container_top_index(path, container, index)?,
                    value,
                },
            };
            return Ok(Some(IrStmt::Container(Box::new(store))));
        }
        let Some((container, indices)) = self.container_element_path(node) else {
            return Ok(None);
        };
        if indices.len() < 2
            || !self
                .container_element_type(container, indices.len())
                .is_some_and(|element| element.is_string())
        {
            return Ok(None);
        }
        Ok(Some(IrStmt::Container(Box::new(
            IrContainerStmt::SetNestedString {
                container,
                indices: self.lower_container_path_indices(path, container, indices)?,
                value,
            },
        ))))
    }

    /// A string actual without its assignment-compatible cast.
    fn string_actual_operand(&self, node: NodeId) -> NodeId {
        match self.kind(node) {
            NodeKind::Expr(ExprKind::Cast { operand, ty, .. }) if ty.kind == "string" => *operand,
            _ => node,
        }
    }

    /// The call operand binding `node`, when it selects one string element of
    /// native container storage, to a string `ref` formal.
    pub(in super::super) fn string_element_ref(
        &mut self,
        path: &str,
        node: NodeId,
        const_ref: bool,
    ) -> Result<Option<IrCallArg>, String> {
        let node = self.string_actual_operand(node);
        self.element_ref(path, node, IrElementRefKind::String, const_ref)
    }

    /// The same for one real element or member and a real `ref` formal.
    pub(in super::super) fn real_element_ref(
        &mut self,
        path: &str,
        node: NodeId,
        shortreal: bool,
        const_ref: bool,
    ) -> Result<Option<IrCallArg>, String> {
        self.element_ref(path, node, IrElementRefKind::Real { shortreal }, const_ref)
    }

    /// The same for one handle element and a handle `ref` formal.
    pub(in super::super) fn handle_element_ref(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrCallArg>, String> {
        self.element_ref(path, node, IrElementRefKind::Handle, false)
    }

    fn element_ref(
        &mut self,
        path: &str,
        node: NodeId,
        kind: IrElementRefKind,
        const_ref: bool,
    ) -> Result<Option<IrCallArg>, String> {
        let selected = self
            .element_select(node)
            .map(|(container, index)| (container.ir, index));
        let Some((container, index)) = selected else {
            return self.member_ref(path, node, kind, const_ref);
        };
        let storage = &self.model.containers[container];
        let selects_kind = match kind {
            IrElementRefKind::String => storage.element.is_string(),
            IrElementRefKind::Handle => storage.element.is_handle(),
            IrElementRefKind::Real { shortreal } => {
                storage.element == IrContainerElement::Real { shortreal }
            }
            IrElementRefKind::Record | IrElementRefKind::Packed { .. } => false,
        };
        if !selects_kind {
            return Ok(None);
        }
        let string_key = matches!(
            storage.kind,
            IrContainerKind::Associative {
                key: IrAssocKey::String
            }
        );
        let (index, key) = if string_key {
            (None, Some(self.lower_string(path, index)?))
        } else {
            (
                Some(self.lower_container_top_index(path, container, index)?),
                None,
            )
        };
        Ok(Some(IrCallArg::ElementRef(Box::new(IrElementRef {
            root: IrElementRoot::Element {
                container,
                index,
                key,
            },
            steps: Vec::new(),
            kind,
            const_ref,
            companions: Vec::new(),
            stop_unselected: None,
            observed: false,
        }))))
    }

    pub(in super::super) fn chandle_target_address(&self, target: &ChandleTarget) -> String {
        match target {
            ChandleTarget::Object(index) => format!("&{}", self.model.objects[*index].c_name),
            ChandleTarget::Local(name) if name.starts_with('*') => name[1..].to_owned(),
            ChandleTarget::Local(name) => format!("&{name}"),
        }
    }

    /// By-value operand of a handle formal. A `process` formal borrows the
    /// caller's counted handle for the call; the callee retains a copy it
    /// keeps.
    pub(in super::super) fn lower_handle_argument(
        &mut self,
        path: &str,
        formal: NodeId,
        actual: NodeId,
    ) -> Result<IrChandleExpr, String> {
        if self.is_process_formal(formal) {
            let value = Box::new(self.lower_process(path, actual)?);
            // A static subroutine keeps the value in plain handle storage
            // after the call returns, so it must hold a pinned identity.
            return Ok(
                if self.db.variable_lifetime(formal) == VariableLifetime::Static {
                    IrChandleExpr::PinnedProcess(value)
                } else {
                    IrChandleExpr::Process(value)
                },
            );
        }
        self.lower_chandle(path, actual)
    }

    /// Whether `node` is a subroutine formal of the built-in `process` class.
    pub(in super::super) fn is_process_formal(&self, node: NodeId) -> bool {
        matches!(self.kind(node), NodeKind::FuncArg { ty, .. }
            if ty.kind == "class" && ty.type_name.as_deref() == Some("process"))
    }

    pub(in super::super) fn lower_chandle(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<IrChandleExpr, String> {
        self.check_stack(node)?;
        self.lower_chandle_unlocated(path, node)
            .map_err(|error| self.locate_error(node, error))
    }

    /// [`Self::lower_chandle`] before its failure is located.
    fn lower_chandle_unlocated(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<IrChandleExpr, String> {
        if let Some(HoistedValue::Handle(name)) = self.hoisted_value(node) {
            let value = IrChandleExpr::LocalRead(name.clone());
            self.note_hoisted_read(node);
            return Ok(value);
        }
        if let Some(error) = self.nested_assignment_in_place_error(node) {
            return Err(error);
        }
        if let Some(operands) = self.enter_call_operands(path, node)? {
            let value = self.lower_chandle(path, node);
            let before = self.leave_call_operands(operands);
            let value = value?;
            if before.is_empty() {
                return Ok(value);
            }
            return Ok(IrChandleExpr::Conditional {
                predicate: Box::new(super::strings::always_after(before)),
                then: Box::new(value),
                otherwise: Box::new(IrChandleExpr::Null),
            });
        }
        // Nested container elements read outside a staged statement, as
        // for strings: the staging runs as an always-true predicate.
        if self.element_staging_possible {
            if let Some((mut before, after)) = self.stage_expression_members(path, node)? {
                let value = self.lower_chandle(path, node);
                self.end_element_member_staging();
                let mut value = value?;
                // The value is read before the changed element is stored.
                if !after.is_empty() {
                    let name = format!("_llg_sh{}", node.0);
                    before.push(IrStmt::Object(Box::new(IrObjectStmt::ChandleDeclareLocal(
                        name.clone(),
                        Some(value),
                    ))));
                    before.extend(after);
                    value = IrChandleExpr::LocalRead(name);
                }
                return Ok(IrChandleExpr::Conditional {
                    predicate: Box::new(super::strings::always_after(before)),
                    then: Box::new(value),
                    otherwise: Box::new(IrChandleExpr::Null),
                });
            }
        }
        if let Some(before) = self.enter_receiver_root(node) {
            let value = self.lower_chandle(path, node);
            self.leave_receiver_root(node, &before);
            return Ok(IrChandleExpr::Conditional {
                predicate: Box::new(super::strings::always_after(before)),
                then: Box::new(value?),
                otherwise: Box::new(IrChandleExpr::Null),
            });
        }
        if let Some(value) = self.native_tagged_chandle(path, node)? {
            return Ok(value);
        }
        // A counted process handle leaving its counted storage for plain
        // handle storage is pinned (see `IrChandleExpr::PinnedProcess`).
        if self.is_counted_process_source(path, node) {
            return Ok(IrChandleExpr::PinnedProcess(Box::new(
                self.lower_process(path, node)?,
            )));
        }
        if let Some(select) = self.native_member_select(path, node)? {
            if let crate::sim::ir::IrNativeLeafExpr::Chandle(value) =
                self.native_member_select_read(path, &select)?
            {
                return Ok(value);
            }
        }
        if let Some(value) = self.lower_container_chandle_query(path, node)? {
            return Ok(value);
        }
        // A popped event element is the synchronization object it holds,
        // as when it is stored (`void'(q.pop_front())`).
        if let Some((container, back)) = self
            .queue_pop_call(node)
            .filter(|(container, _)| self.model.containers[*container].element.is_event())
        {
            return Ok(IrChandleExpr::QueuePop { container, back });
        }
        if self.element_leaf_kind(node) == Some(IrClassFieldType::Chandle) {
            if let Some((name, _)) = self.element_leaf_symbol(path, node, false)? {
                return Ok(IrChandleExpr::LocalRead(name));
            }
        }
        if let Some((predicate, then, otherwise)) =
            self.lower_native_conditional_parts(path, node, is_handle_shape)?
        {
            let then = self.lower_chandle(path, then)?;
            let otherwise = self.lower_chandle(path, otherwise)?;
            if self
                .query_descriptor(node)
                .is_some_and(|descriptor| descriptor.info.kind == "class")
            {
                return Ok(class_conditional(node, predicate, then, otherwise));
            }
            return Ok(IrChandleExpr::Conditional {
                predicate: Box::new(predicate),
                then: Box::new(then),
                otherwise: Box::new(otherwise),
            });
        }
        if let NodeKind::Expr(ExprKind::Cast { operand, ty, .. }) = self.kind(node) {
            if is_handle_kind(&ty.kind) {
                return self.lower_chandle(path, *operand);
            }
        }
        // A mailbox constructor in any handle storage (a class property, a
        // record member) needs the specialization's element type (SIM-017).
        if matches!(self.kind(node), NodeKind::Expr(ExprKind::NewClass { .. }))
            && self.is_mailbox_expr(path, node)
        {
            let element = self.mailbox_element_for_decl(node);
            return Ok(IrChandleExpr::Mailbox(Box::new(
                self.lower_mailbox_expr(path, node, element)?,
            )));
        }
        if let NodeKind::Expr(ExprKind::NewClass {
            class_name,
            class_type,
            constructor,
            is_super_class,
        }) = self.kind(node)
        {
            return self.lower_new_class(
                path,
                node,
                class_name.as_deref(),
                *class_type,
                *constructor,
                *is_super_class,
            );
        }
        if let NodeKind::Expr(ExprKind::NewCovergroup { group_type, args }) = self.kind(node) {
            let args = args.clone();
            return self.lower_new_covergroup(path, node, *group_type, &args);
        }
        if let NodeKind::Expr(ExprKind::CopyClass { source, class_type }) = self.kind(node) {
            return self.lower_class_copy(path, node, *source, *class_type);
        }
        if matches!(
            self.kind(node),
            NodeKind::Expr(ExprKind::Constant {
                const_type: ConstantType::Null,
                ..
            })
        ) {
            return Ok(IrChandleExpr::Null);
        }
        let scope = match self.kind(node) {
            NodeKind::Expr(ExprKind::ScopeRef { target }) => Some(*target),
            // An element of an array of interface instances.
            NodeKind::ModuleInst { .. } => Some(node),
            _ => None,
        };
        if let Some(target) = scope {
            if let Some((descriptor, instance)) = self.virtual_interface_instances.get(&target) {
                let env = self
                    .model
                    .virtual_interfaces
                    .get(*descriptor)
                    .and_then(|interface| interface.instances.get(*instance))
                    .ok_or_else(|| {
                        format!(
                            "virtual interface target `{}` has no runtime environment in `{path}`",
                            self.node(target).full_name
                        )
                    })?;
                let _ = env;
                return Ok(IrChandleExpr::InterfaceInstance {
                    interface: *descriptor,
                    instance: *instance,
                });
            }
            if matches!(
                self.kind(target),
                NodeKind::ModuleInst {
                    is_interface: true,
                    ..
                }
            ) {
                return Err(format!(
                    "virtual interface target `{}` has no compatible runtime descriptor in `{path}`",
                    self.node(target).full_name
                ));
            }
        }
        if let Some(address) = self.class_field_chandle_lvalue(path, node)? {
            return Ok(IrChandleExpr::LocalRead(address));
        }
        let target = match self.kind(node) {
            NodeKind::Expr(ExprKind::Ref { target }) => *target,
            _ => Some(node),
        };
        // `this` of a constraint block names the randomized object.
        if let Some(receiver) = target.and_then(|target| self.rand_this_receiver(target)) {
            return Ok(receiver);
        }
        // `this` (a reserved word) names the frontend's implicit receiver
        // variable of a non-static method: the activation's receiver.
        if let Some(receiver) = target
            .filter(|target| {
                self.node(*target).name == "this"
                    && matches!(self.kind(*target), NodeKind::Var { ty } if is_handle_kind(&ty.kind))
            })
            .and_then(|_| self.method_receiver())
        {
            return Ok(receiver);
        }
        if let Some(captured) = self
            .capture_target(node)
            .or_else(|| target.filter(|target| self.capture_locals.contains_key(target)))
        {
            let binding = self
                .capture_binding(captured)
                .expect("capture target must have a binding");
            if binding.storage.kind() == StorageKind::Opaque {
                return Ok(IrChandleExpr::LocalRead(Codegen::capture_local_name(
                    binding.storage,
                )));
            }
        }
        if let Some(target) = target.and_then(|target| self.proc_mailbox_local_name(target)) {
            return Ok(IrChandleExpr::LocalRead(target.to_owned()));
        }
        if let Some(index) = target.and_then(|target| {
            self.proc_mailbox_static_objects
                .get(&(self.inst, target))
                .copied()
        }) {
            return Ok(IrChandleExpr::Read(index));
        }
        if let Some((_, name)) = self.lexical_proc_mailbox_local(node) {
            return Ok(IrChandleExpr::LocalRead(name.to_owned()));
        }
        if let Some(function) = &self.func {
            if let Some(value) = target.and_then(|target| function.chandle_read.get(&target)) {
                return Ok(value.clone());
            }
            if matches!(
                self.kind(node),
                NodeKind::Expr(ExprKind::Ref { target: None })
            ) {
                if let Some((_, value)) = function
                    .chandle_read
                    .iter()
                    .find(|(target, _)| self.node(**target).name == self.node(node).name)
                {
                    return Ok(value.clone());
                }
            }
        }
        // Module/class object storage is collected before procedural locals.
        // Resolve it first so a top-level semaphore is not mistaken for a
        // second hidden procedural object for the same declaration.
        if let Some(index) = self.object_of(path, node) {
            if matches!(
                self.model.objects[index].ty,
                IrObjectType::Chandle | IrObjectType::Semaphore
            ) {
                return Ok(IrChandleExpr::Read(index));
            }
        }
        if let Some(name) = target.and_then(|target| self.proc_semaphore_local_name(target)) {
            return Ok(IrChandleExpr::LocalRead(name.to_owned()));
        }
        if let Some(variable) = self.lexical_proc_semaphore_decl(node) {
            if let Some(name) = self.proc_semaphore_local_name(variable) {
                return Ok(IrChandleExpr::LocalRead(name.to_owned()));
            }
            if self.db.variable_lifetime(variable) == VariableLifetime::Static {
                let index = self.collect_semaphore_static_object(path, variable)?;
                return Ok(IrChandleExpr::Read(index));
            }
        }
        if let Some(variable) = target.filter(|target| {
            matches!(
                self.kind(*target),
                NodeKind::Var { ty }
                    if ty.kind == "class" && ty.type_name.as_deref() == Some("semaphore")
            )
        }) {
            if let Some(name) = self.proc_semaphore_local_name(variable) {
                return Ok(IrChandleExpr::LocalRead(name.to_owned()));
            }
            if self.db.variable_lifetime(variable) == VariableLifetime::Static {
                let index = self.collect_semaphore_static_object(path, variable)?;
                return Ok(IrChandleExpr::Read(index));
            }
        }
        let callable = match self.kind(node) {
            NodeKind::FuncCall {
                is_task: false,
                callee,
                ..
            } => Some(*callee),
            NodeKind::MethodCall { callee, .. } if self.is_class_method_call(node) => Some(*callee),
            _ => None,
        };
        if let Some(callee) = callable {
            let (ft, callee_inst) =
                self.resolve_callee_env(self.inst, &self.node(node).name, false, callee)?;
            let meta = self
                .func_meta
                .get(&ft)
                .cloned()
                .ok_or_else(|| format!("function `{}` has no C name", self.node(ft).name))?;
            if !meta.ret_chandle {
                return Err(format!(
                    "function `{}` does not return chandle",
                    self.node(ft).name
                ));
            }
            let args = self.call_argument_nodes(node);
            let bound = self.bind_call_args(self.inst, &meta.formals, &args)?;
            let dispatch = self.record_ref_dispatch(node, false);
            let function =
                self.record_ref_callee(ft, callee_inst, &meta.formals, &bound, meta.ir, dispatch)?;
            let name = self.node(ft).name.clone();
            let mut copies = CallElementCopies::default();
            let args = self.lower_call_arguments(
                path,
                node,
                &name,
                callee_inst,
                &meta.formals,
                &bound,
                &mut copies,
                true,
            )?;
            let call = IrChandleExpr::Call {
                receiver: self.class_method_receiver(path, node)?.map(Box::new),
                virtual_dispatch: self.class_method_virtual_dispatch(node),
                function,
                args,
                depth: parse_depth(&self.depth_arg),
                vpi_call: self.vpi_call_origin(node),
            };
            if copies.before.is_empty() && copies.after.is_empty() {
                return Ok(call);
            }
            // The handle is read after the copies are stored.
            let result = format!("_llg_hret{}", node.0);
            let mut statements = copies.before;
            statements.push(IrStmt::Object(Box::new(IrObjectStmt::ChandleDeclareLocal(
                result.clone(),
                Some(call),
            ))));
            statements.extend(copies.after);
            return Ok(IrChandleExpr::Conditional {
                predicate: Box::new(super::strings::always_after(statements)),
                then: Box::new(IrChandleExpr::LocalRead(result)),
                otherwise: Box::new(IrChandleExpr::Null),
            });
        }
        if let Some(nested) = self.virtual_interface_nested_value(path, node)? {
            return Ok(nested);
        }
        Err(format!(
            "chandle values can only be copied from chandle or null (`{}` in `{path}`)",
            self.message_text(node, &self.node(node).name)
        ))
    }
}

/// The frontend type shape of a chandle value.
pub(in super::super) fn chandle_shape() -> TypeShape {
    TypeShape::Opaque {
        kind: "Chandle".to_owned(),
    }
}

/// Whether `shape` is a value kept as a native pointer: a chandle, a class
/// handle or a virtual interface.
pub(in super::super) fn is_handle_shape(shape: &TypeShape) -> bool {
    matches!(shape, TypeShape::Opaque { kind } if matches!(kind.as_str(), "Chandle" | "Class" | "VirtualInterface"))
}

/// A conditional operator with class operands (SV 11.4.11): an ambiguous
/// predicate gives null, even when both operands are the same handle, and
/// evaluates neither operand. The predicate is reduced once into a local, and
/// each arm is taken only on a known true or known false value.
fn class_conditional(
    node: NodeId,
    predicate: IrExpr,
    then: IrChandleExpr,
    otherwise: IrChandleExpr,
) -> IrChandleExpr {
    let known = matches!(
        predicate.kind(),
        IrExprKind::Const(_)
            | IrExprKind::Bin {
                op: IrBinOp::CaseEq | IrBinOp::CaseNeq,
                ..
            }
    );
    if known || predicate.is_real() {
        return IrChandleExpr::Conditional {
            predicate: Box::new(predicate),
            then: Box::new(then),
            otherwise: Box::new(otherwise),
        };
    }
    let name = format!("_llg_cond{}", node.0);
    let truth = IrExpr::new(
        IrExprKind::Un {
            op: IrUnOp::RedOr,
            a: Box::new(predicate),
        },
        1,
        false,
        None,
    );
    let local = || IrExpr::new(IrExprKind::LocalRead(name.clone()), 1, false, None);
    let is = |value: i128| {
        IrExpr::new(
            IrExprKind::Bin {
                op: IrBinOp::CaseEq,
                a: Box::new(local()),
                b: Box::new(super::super::containers::pattern_key_expr(
                    value, 1, false, false,
                )),
            },
            1,
            false,
            None,
        )
    };
    let is_true = is(1);
    let is_false = is(0);
    IrChandleExpr::Conditional {
        predicate: Box::new(IrExpr::new(
            IrExprKind::Sequence(Box::new(crate::sim::ir::IrSequenceExpr {
                statements: vec![IrStmt::DeclLocal {
                    name: name.clone(),
                    width: 1,
                    signed: false,
                    two_state: false,
                    init: Some(Box::new(truth)),
                }],
                value: is_true,
            })),
            1,
            false,
            None,
        )),
        then: Box::new(then),
        otherwise: Box::new(IrChandleExpr::Conditional {
            predicate: Box::new(is_false),
            then: Box::new(otherwise),
            otherwise: Box::new(IrChandleExpr::Null),
        }),
    }
}
