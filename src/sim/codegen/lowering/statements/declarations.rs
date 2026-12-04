//! Declarations.

use super::*;

impl EmitCtx<'_, '_> {
    /// A named event declared in a subroutine body. An automatic event gets
    /// a fresh synchronization object at each declaration entry (SV 6.17,
    /// 6.21); a static one is one object per declaration and instance.
    fn lower_subroutine_event(&mut self, declaration: NodeId) -> Result<Vec<IrStmt>, String> {
        let name = self.cg.node(declaration).name.clone();
        match self.cg.db.variable_lifetime(declaration) {
            VariableLifetime::Automatic => {
                let handle = format!("_llg_event_{}", declaration.index());
                self.cg
                    .local_event_handles
                    .insert(declaration, handle.clone());
                let mut statements = vec![IrStmt::EventDeclare { name: handle }];
                if let Some(initializer) = self.cg.db.var_initializer(declaration) {
                    statements.push(self.cg.event_initializer(
                        &self.path,
                        declaration,
                        initializer,
                    )?);
                }
                Ok(statements)
            }
            VariableLifetime::Static => {
                if !self.cg.event_globals.contains_key(&declaration) {
                    let scope = self.cg.block_storage_scope(&self.path, declaration);
                    let global = self.cg.event_global_name(&scope, &name);
                    self.cg
                        .collect_event_global(&self.path, declaration, global);
                }
                Ok(Vec::new())
            }
            VariableLifetime::Unavailable => Err(format!(
                "resolved lifetime is unavailable for subroutine event `{name}` in `{}`",
                self.path
            )),
        }
    }

    pub(super) fn lower_variable_decl(
        &mut self,
        declaration: NodeId,
    ) -> Result<Vec<IrStmt>, String> {
        if self.func.is_some()
            && matches!(self.cg.kind(declaration), NodeKind::NamedEvent)
            && self.cg.db.event_array_meta(declaration).is_none()
        {
            return self.lower_subroutine_event(declaration);
        }
        if self.func.is_some() && self.cg.record_declaration(declaration) {
            return self.cg.lower_record_local(&self.path, declaration);
        }
        if self.func.is_none() {
            if let Some(name) = self.cg.collect_branch_handle(declaration) {
                let value = self
                    .cg
                    .db
                    .var_initializer(declaration)
                    .map(|initializer| self.cg.lower_chandle(&self.path, initializer))
                    .transpose()?;
                return Ok(vec![IrStmt::Object(Box::new(
                    IrObjectStmt::ChandleDeclareLocal(name, value),
                ))]);
            }
            if let Some(statements) = self
                .cg
                .lower_block_record_declaration(&self.path, declaration)?
            {
                return Ok(statements);
            }
            if let Some(statements) = self
                .cg
                .lower_block_native_declaration(&self.path, declaration)?
            {
                return Ok(statements);
            }
            // A block event live in two activations is a local object.
            if matches!(self.cg.kind(declaration), NodeKind::NamedEvent) {
                if let Some(name) = self.cg.local_event_handles.get(&declaration).cloned() {
                    let mut statements = vec![IrStmt::EventDeclare { name }];
                    if let Some(initializer) = self.cg.db.var_initializer(declaration) {
                        statements.push(self.cg.event_initializer(
                            &self.path,
                            declaration,
                            initializer,
                        )?);
                    }
                    return Ok(statements);
                }
            }
            // Block events own model storage; an automatic one takes its
            // initial value at each entry.
            if matches!(self.cg.kind(declaration), NodeKind::NamedEvent)
                && self.cg.event_globals.contains_key(&declaration)
            {
                return match self.cg.db.var_initializer(declaration) {
                    Some(initializer)
                        if self.cg.db.variable_lifetime(declaration)
                            == VariableLifetime::Automatic =>
                    {
                        Ok(vec![self.cg.event_initializer(
                            &self.path,
                            declaration,
                            initializer,
                        )?])
                    }
                    _ => Ok(Vec::new()),
                };
            }
        }
        if self.func.is_none()
            && self.cg.db.variable_lifetime(declaration) == VariableLifetime::Automatic
            && self.cg.automatic_block_record(&self.path, declaration)?
        {
            // Automatic procedural-block records are lexical columns
            // declared and initialized at each block entry.
            return self.cg.lower_record_local(&self.path, declaration);
        }
        let container = if self.func.is_some() && self.cg.is_subroutine_container(declaration) {
            self.cg
                .container_globals
                .get(&declaration)
                .map(|info| info.ir)
        } else if self.cg.subroutine_container_meta(declaration).is_some() {
            let scope = self.cg.inst;
            self.cg.procedural_container(declaration, scope)?
        } else {
            None
        };
        if let Some(container) = container {
            // Container locals: automatic storage is created empty at each
            // entry and then initialized; static storage persists and its
            // initializer runs once with the static initializers.
            if !self.cg.model.containers[container].activation {
                return Ok(Vec::new());
            }
            // A container that fork branches use lives in a shared frame.
            let declare = if self.cg.fork_shared(declaration) {
                self.cg.shared_locals.insert(declaration);
                IrContainerStmt::SharedDeclare(container)
            } else {
                IrContainerStmt::Declare(container)
            };
            let mut statements = vec![IrStmt::Container(Box::new(declare))];
            let initializer = self.cg.db.var_initializer(declaration).or_else(|| {
                self.cg
                    .db
                    .array_meta(declaration)
                    .or_else(|| self.cg.db.event_array_meta(declaration))
                    .and_then(|meta| meta.init)
            });
            if let Some(initializer) = initializer {
                // A member of an element is read from a staged copy.
                let staging = self.cg.element_staging_possible
                    && self.cg.staged_element_members.is_empty()
                    && self.cg.staged_nested_elements.is_empty();
                if staging {
                    statements.extend(self.cg.stage_initializer(&self.path, initializer)?);
                }
                let assignment = self.cg.lower_container_assignment(
                    &self.path,
                    declaration,
                    initializer,
                    true,
                    Operation::Assignment,
                );
                if staging {
                    self.cg.end_element_member_staging();
                }
                statements.push(
                    assignment?.ok_or("container local initializer has no container assignment")?,
                );
            }
            return Ok(statements);
        }
        if let Some(value) = self.cg.native_roots.get(&declaration).copied() {
            // Native record locals, also those of a detached function branch:
            // automatic storage is a lexical value initialized at each entry;
            // static storage persists.
            if !self.cg.model.native_values[value].activation {
                // Static storage initializes once in the static schedule
                // (SV 6.21, 10.5), never at the declaration statement.
                if let Some(initializer) = self.cg.db.var_initializer(declaration) {
                    if self.cg.native_record_initialized.insert(declaration) {
                        self.cg.reserve_initializer_order(declaration);
                        self.cg.native_record_initializers.push((
                            declaration,
                            value,
                            initializer,
                            self.path.clone(),
                        ));
                    }
                }
                return Ok(Vec::new());
            }
            // A record that fork branches use lives in a shared frame.
            let declare = if self.cg.fork_shared(declaration) {
                self.cg.shared_locals.insert(declaration);
                IrStmt::NativeValueSharedDeclare(value)
            } else {
                IrStmt::NativeValueDeclare(value)
            };
            let mut statements = vec![declare];
            if let Some(initializer) = self.cg.db.var_initializer(declaration) {
                let path = &self.path;
                statements.extend(self.cg.lower_staged_record_initializer(
                    path,
                    initializer,
                    |cg| {
                        Ok(vec![cg
                            .lower_native_value_assignment(
                                path,
                                declaration,
                                initializer,
                                false,
                                Operation::Assignment,
                            )?
                            .ok_or(
                                "native local initializer has no record assignment",
                            )?])
                    },
                )?);
            }
            return Ok(statements);
        }
        // Procedural-block real arrays keep `double` cells, as subroutine
        // real arrays do (`real_arrays.rs`); a static one has no statement.
        if self.func.is_none()
            && matches!(
                self.cg.kind(declaration),
                NodeKind::Array { .. } | NodeKind::Var { .. }
            )
            && self.cg.prepare_real_array_local(declaration)?
            && !self.cg.model.arrays[self.cg.array_globals[&declaration].ir].activation
        {
            return Ok(Vec::new());
        }
        // Procedural-block descriptor arrays: static storage is persistent
        // and initializes once in the static schedule (SV §6.21); automatic
        // storage is a lexical activation initialized at each entry.
        if self.func.is_none()
            && self.cg.descriptor_declaration(declaration)
            && !self.cg.array_globals.contains_key(&declaration)
        {
            let automatic =
                self.cg.db.variable_lifetime(declaration) == VariableLifetime::Automatic;
            let mut info = self.cg.fixed_activation_array(declaration)?;
            if automatic {
                self.cg.model.arrays[info.ir].activation = true;
            } else {
                self.cg.make_fixed_array_persistent(&mut info);
            }
            self.cg.array_globals.insert(declaration, info);
            if !automatic {
                if let Some(initializer) = self.cg.db.var_initializer(declaration).or_else(|| {
                    self.cg
                        .db
                        .array_meta(declaration)
                        .and_then(|meta| meta.init)
                }) {
                    self.cg.reserve_initializer_order(declaration);
                    self.cg.array_initializers.push((declaration, initializer));
                }
                return Ok(Vec::new());
            }
        }
        if let Some(array) = self
            .cg
            .array_globals
            .get(&declaration)
            .cloned()
            .filter(|array| self.cg.model.arrays[array.ir].activation)
        {
            // An array that detached fork branches name lives in a shared
            // frame.
            let declare = if self.cg.fork_shared(declaration) {
                self.cg.shared_locals.insert(declaration);
                IrStmt::FixedArraySharedDeclare(array.ir)
            } else {
                IrStmt::FixedArrayDeclare(array.ir)
            };
            let mut statements = vec![declare];
            if let Some(value) = self.cg.db.var_initializer(declaration).or_else(|| {
                self.cg
                    .db
                    .array_meta(declaration)
                    .and_then(|meta| meta.init)
            }) {
                statements.push(
                    self.cg
                        .lower_p30_fixed_array_assignment(
                            &self.path,
                            declaration,
                            value,
                            true,
                            Operation::Assignment,
                        )?
                        .ok_or("fixed local initializer has no array assignment")?,
                );
            }
            return Ok(statements);
        }
        if self.func.is_some() {
            return match self.cg.db.variable_lifetime(declaration) {
                VariableLifetime::Static => Ok(Vec::new()),
                VariableLifetime::Automatic => {
                    // A fork-shared process local is plain handle storage
                    // declared by the generic handle branch below.
                    if matches!(
                        self.cg.kind(declaration),
                        NodeKind::Var { ty }
                            if ty.kind == "class" && ty.type_name.as_deref() == Some("process")
                    ) && self
                        .func
                        .as_ref()
                        .is_some_and(|function| !function.chandle_read.contains_key(&declaration))
                    {
                        let name = self
                            .func
                            .as_ref()
                            .and_then(|function| function.process_read.get(&declaration))
                            .and_then(|value| match value {
                                crate::sim::ir::IrProcessExpr::LocalRead(name) => {
                                    Some(name.clone())
                                }
                                _ => None,
                            })
                            .ok_or_else(|| {
                                format!(
                                    "automatic process variable `{}` has no local storage",
                                    self.cg.node(declaration).name
                                )
                            })?;
                        let init = self
                            .cg
                            .db
                            .var_initializer(declaration)
                            .map(|initializer| self.cg.lower_process(&self.path, initializer))
                            .transpose()?;
                        return Ok(vec![IrStmt::Object(Box::new(
                            IrObjectStmt::ProcessDeclareLocal(name, init),
                        ))]);
                    }
                    if matches!(self.cg.kind(declaration), NodeKind::Var { ty } if ty.kind == "class")
                        && self.cg.is_mailbox_expr(&self.path, declaration)
                    {
                        let name = self
                            .func
                            .as_ref()
                            .and_then(|function| function.chandle_read.get(&declaration))
                            .and_then(|value| match value {
                                IrChandleExpr::LocalRead(name) => Some(name.clone()),
                                _ => None,
                            })
                            .ok_or_else(|| {
                                format!(
                                    "automatic mailbox variable `{}` has no local storage",
                                    self.cg.node(declaration).name
                                )
                            })?;
                        let init = self
                            .cg
                            .db
                            .var_initializer(declaration)
                            .map(|initializer| {
                                self.cg.lower_mailbox_expr(
                                    &self.path,
                                    initializer,
                                    self.cg.mailbox_element_for_decl(declaration),
                                )
                            })
                            .transpose()?;
                        let mut statements = vec![IrStmt::Object(Box::new(
                            self.handle_declaration(declaration, name.clone(), None),
                        ))];
                        if let Some(init) = init {
                            statements.push(IrStmt::Object(Box::new(
                                IrObjectStmt::MailboxAssignLocal(name, init),
                            )));
                        }
                        return Ok(statements);
                    }
                    if matches!(self.cg.kind(declaration), NodeKind::Var { ty } if is_handle_kind(&ty.kind))
                    {
                        let name = self
                            .func
                            .as_ref()
                            .and_then(|function| function.chandle_read.get(&declaration))
                            .and_then(|value| match value {
                                IrChandleExpr::LocalRead(name) => Some(name.clone()),
                                _ => None,
                            })
                            .ok_or_else(|| {
                                format!(
                                    "automatic chandle variable `{}` has no local storage",
                                    self.cg.node(declaration).name
                                )
                            })?;
                        let init = self
                            .cg
                            .db
                            .var_initializer(declaration)
                            .map(|initializer| self.cg.lower_chandle(&self.path, initializer))
                            .transpose()?;
                        return Ok(vec![IrStmt::Object(Box::new(self.handle_declaration(
                            declaration,
                            name,
                            init,
                        )))]);
                    }
                    if matches!(self.cg.kind(declaration), NodeKind::Var { ty } if ty.kind == "string")
                    {
                        let name = self
                            .func
                            .as_ref()
                            .and_then(|function| function.locals.get(&declaration))
                            .map(|(name, ..)| name.clone())
                            .ok_or_else(|| {
                                format!(
                                    "automatic string variable `{}` has no local storage",
                                    self.cg.node(declaration).name
                                )
                            })?;
                        let init = self
                            .cg
                            .db
                            .var_initializer(declaration)
                            .map(|initializer| self.cg.lower_string(&self.path, initializer))
                            .transpose()?;
                        if self.cg.fork_shared(declaration) {
                            self.cg.shared_locals.insert(declaration);
                            let observed = self.cg.native_observed(declaration, self.inst);
                            return Ok(vec![IrStmt::SharedString {
                                name,
                                init,
                                observed,
                            }]);
                        }
                        return Ok(vec![IrStmt::DeclString { name, init }]);
                    }
                    let (_, width, signed, two_state, shortreal) = self
                        .func
                        .as_ref()
                        .and_then(|function| function.locals.get(&declaration))
                        .cloned()
                        .ok_or_else(|| {
                            format!(
                                "automatic subprogram variable `{}` has no local storage",
                                self.cg.node(declaration).name
                            )
                        })?;
                    let initializer = self.cg.db.var_initializer(declaration).or_else(|| {
                        self.cg
                            .db
                            .array_meta(declaration)
                            .and_then(|array| array.init)
                    });
                    let (initializer, element) = self.split_record_element(initializer);
                    // A record's two-state flag describes its type for `ref`
                    // binding. Its value is two-state member by member, so
                    // whole stores convert nothing.
                    let store_two_state = two_state
                        && matches!(
                            self.cg.kind(declaration),
                            NodeKind::Var { ty } | NodeKind::Array { ty }
                                if is_two_state_kind(&ty.kind)
                        );
                    let init = initializer
                        .map(|initializer| {
                            let expression = self.cg.lower_expr(&self.path, initializer)?;
                            if width == 0 {
                                Ok(IrExpr::new(
                                    IrExprKind::CastToReal {
                                        a: Box::new(expression),
                                        shortreal,
                                    },
                                    0,
                                    false,
                                    None,
                                ))
                            } else {
                                ir_to_storage(expression, width, signed, store_two_state)
                            }
                            .map(Box::new)
                        })
                        .transpose()?;
                    let init = init
                        .or_else(|| {
                            self.cg.fixed_default_literal(declaration).map(|value| {
                                Box::new(IrExpr::new(IrExprKind::Const(value), width, signed, None))
                            })
                        })
                        .or_else(|| default_real_local_initializer(width));
                    let name = self
                        .func
                        .as_ref()
                        .and_then(|function| function.locals.get(&declaration))
                        .map(|(name, ..)| name.clone())
                        .expect("automatic local storage checked above");
                    let declare = self.automatic_local(
                        declaration,
                        name,
                        width,
                        signed,
                        store_two_state,
                        init,
                    );
                    self.with_record_element(declaration, declare, element)
                }
                VariableLifetime::Unavailable => Err(format!(
                    "resolved lifetime is unavailable for subprogram variable `{}` in `{}`",
                    self.cg.node(declaration).name,
                    self.path
                )),
            };
        }

        if matches!(
            self.cg.kind(declaration),
            NodeKind::Var { ty }
                if ty.kind == "class" && ty.type_name.as_deref() == Some("process")
        ) {
            let target = self.cg.collect_process_local(&self.path, declaration)?;
            let init = self
                .cg
                .db
                .var_initializer(declaration)
                .map(|initializer| self.cg.lower_process(&self.path, initializer))
                .transpose()?;
            return Ok(match target {
                ProcessTarget::Local(name) => vec![IrStmt::Object(Box::new(
                    IrObjectStmt::ProcessDeclareLocal(name, init),
                ))],
                ProcessTarget::Object(index) => init
                    .map(|value| {
                        vec![IrStmt::Object(Box::new(IrObjectStmt::ProcessAssign(
                            index, value,
                        )))]
                    })
                    .unwrap_or_default(),
            });
        }

        if matches!(
            self.cg.kind(declaration),
            NodeKind::Var { ty }
                if ty.kind == "class" && ty.type_name.as_deref() == Some("semaphore")
        ) {
            let target = self.cg.collect_semaphore_local(&self.path, declaration)?;
            let init = self
                .cg
                .db
                .var_initializer(declaration)
                .map(|initializer| self.cg.lower_chandle(&self.path, initializer))
                .transpose()?;
            return Ok(match target {
                ChandleTarget::Local(name) => vec![IrStmt::Object(Box::new(
                    IrObjectStmt::ChandleDeclareLocal(name, init),
                ))],
                ChandleTarget::Object(_) => Vec::new(),
            });
        }

        if self.cg.is_mailbox_expr(&self.path, declaration) {
            if self.cg.db.variable_lifetime(declaration) == VariableLifetime::Static {
                self.cg
                    .collect_mailbox_static_object(&self.path, declaration)?;
                return Ok(Vec::new());
            }
            let name = self.cg.collect_mailbox_local(&self.path, declaration)?;
            let init = self
                .cg
                .db
                .var_initializer(declaration)
                .map(|initializer| {
                    self.cg.lower_mailbox_expr(
                        &self.path,
                        initializer,
                        self.cg.mailbox_element_for_decl(declaration),
                    )
                })
                .transpose()?;
            let mut statements = vec![IrStmt::Object(Box::new(IrObjectStmt::ChandleDeclareLocal(
                name.clone(),
                None,
            )))];
            if let Some(init) = init {
                statements.push(IrStmt::Object(Box::new(IrObjectStmt::MailboxAssignLocal(
                    name, init,
                ))));
            }
            return Ok(statements);
        }

        let info = self.cg.collect_loop_var(&self.path, declaration)?;
        if info.static_signal.is_some() {
            return Ok(Vec::new());
        }
        let initializer = self.cg.db.var_initializer(declaration).or_else(|| {
            self.cg
                .db
                .array_meta(declaration)
                .and_then(|array| array.init)
        });
        let (initializer, element) = self.split_record_element(initializer);
        // A record read from a nested container element (`p_t z = pas["x"][1]`)
        // is no scalar value until its element is staged: the declaration
        // takes its default and a staged assignment stores the initializer.
        let (initializer, staged) = match initializer {
            Some(source) if self.cg.record_initializer_stages(declaration, source) => {
                (None, Some(source))
            }
            other => (other, None),
        };
        let init = initializer
            .map(|initializer| {
                let expr = self.cg.lower_expr(&self.path, initializer)?;
                ir_to_storage(expr, info.width, info.signed, info.two_state).map(Box::new)
            })
            .transpose()?;
        let init = init
            .or_else(|| {
                self.cg.fixed_default_literal(declaration).map(|value| {
                    Box::new(IrExpr::new(
                        IrExprKind::Const(value),
                        info.width,
                        info.signed,
                        None,
                    ))
                })
            })
            .or_else(|| default_real_local_initializer(info.width));
        let declare = self.automatic_local(
            declaration,
            info.c_name,
            info.width,
            info.signed,
            info.two_state,
            init,
        );
        let mut statements = self.with_record_element(declaration, declare, element)?;
        if let Some(source) = staged {
            let path = &self.path;
            statements.extend(
                self.cg
                    .lower_staged_record_initializer(path, source, |cg| {
                        Ok(vec![cg
                            .lower_unpacked_aggregate_assignment(
                                path,
                                declaration,
                                source,
                                false,
                                Operation::Assignment,
                            )?
                            .ok_or(
                                "record local initializer has no record assignment",
                            )?])
                    })?,
            );
        }
        Ok(statements)
    }

    /// Separate an initializer naming a whole record element. It is no
    /// scalar value, so it stores through the assignment that reads one.
    fn split_record_element(
        &self,
        initializer: Option<NodeId>,
    ) -> (Option<NodeId>, Option<NodeId>) {
        match initializer {
            Some(node) if self.cg.is_container_record(node) => (None, Some(node)),
            other => (other, None),
        }
    }

    fn with_record_element(
        &mut self,
        declaration: NodeId,
        declare: IrStmt,
        element: Option<NodeId>,
    ) -> Result<Vec<IrStmt>, String> {
        let mut statements = vec![declare];
        if let Some(element) = element {
            statements.push(
                self.cg
                    .lower_native_value_assignment(
                        &self.path,
                        declaration,
                        element,
                        false,
                        Operation::Assignment,
                    )?
                    .ok_or("record element initializer has no record assignment")?,
            );
        }
        Ok(statements)
    }

    /// The declaration of an automatic handle local: a shared frame slot
    /// when a fork branch also uses it.
    fn handle_declaration(
        &mut self,
        declaration: NodeId,
        name: String,
        init: Option<IrChandleExpr>,
    ) -> IrObjectStmt {
        if self.cg.fork_shared(declaration) {
            self.cg.shared_locals.insert(declaration);
            IrObjectStmt::ChandleDeclareShared(name, init)
        } else {
            IrObjectStmt::ChandleDeclareLocal(name, init)
        }
    }

    /// The declaration of an automatic packed or real variable: a shared
    /// frame cell when a `join_none`/`join_any` branch also uses it.
    fn automatic_local(
        &mut self,
        declaration: NodeId,
        name: String,
        width: u32,
        signed: bool,
        two_state: bool,
        init: Option<Box<IrExpr>>,
    ) -> IrStmt {
        if self.cg.fork_shared(declaration) {
            self.cg.shared_locals.insert(declaration);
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
}
