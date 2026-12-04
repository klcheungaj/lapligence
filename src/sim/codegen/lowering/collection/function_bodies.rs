//! Function bodies.

use super::*;
use crate::sim::ir::{IrVpiAutoStorage, IrVpiAutomatic};
use crate::IdSet;

impl<'a> Codegen<'a> {
    /// Emit one static C function for a function/task definition.  The body
    /// statements are emitted with the io_decls mapped to the C parameters and
    /// the locals to C locals; the function-name variable maps to a local
    /// `_ret` that `return` reads.
    pub(super) fn emit_func_task(
        &mut self,
        path: &str,
        inst: NodeId,
        ft: NodeId,
    ) -> Result<(), String> {
        self.emit_func_task_with(path, inst, ft, None)
    }

    /// Lower the bodies of the task specializations requested by call sites.
    /// Lowering one can request more (a specialization forwards its bound
    /// `ref` formals to other tasks), so drain until none remain.
    pub(in super::super) fn emit_task_specializations(&mut self) -> Result<(), String> {
        while let Some(specialization) = self.pending_specializations.pop() {
            let path = self.scope_path_of(specialization.inst);
            self.emit_func_task_with(
                &path,
                specialization.inst,
                specialization.task,
                Some(&specialization),
            )?;
        }
        Ok(())
    }

    /// The model function for `task` (a task or function) with its static
    /// `ref` formals bound to `statics` and its native record `ref` formals
    /// bound to `records`, creating it on first use. The clone keeps the
    /// template's signature: callers still pass the reference descriptors,
    /// which the body ignores for the bound formals, and null parameters for
    /// the bound records ([`IrCallArg::NativeRefBound`]). Formals at
    /// `watched` stay native record `ref` formals and take the change marker
    /// of their element (`IrFormal::record_marker`).
    pub(in super::super) fn task_specialization_watching(
        &mut self,
        task: NodeId,
        inst: NodeId,
        statics: Vec<StaticRef>,
        records: Vec<RecordRefBinding>,
        watched: Vec<usize>,
    ) -> Result<usize, String> {
        let signals = statics
            .iter()
            .map(|bound| match bound.lhs {
                IrLhs::Whole(signal) => Ok(signal),
                _ => Err("task specialization requires a whole-signal actual".to_owned()),
            })
            .collect::<Result<Vec<_>, String>>()?;
        let key = (task, inst, signals, records.clone(), watched.clone());
        if let Some(index) = self.task_specializations.get(&key) {
            return Ok(*index);
        }
        let formals = self.func_formals(task);
        let template = self
            .func_meta
            .get(&task)
            .map(|meta| meta.ir)
            .ok_or_else(|| format!("task `{}` has no model entry", self.node(task).name))?;
        let bound_native_refs = records
            .iter()
            // A cell formal changes form and a column formal keeps passing
            // its columns: neither has a null native value.
            .filter(|binding| {
                !binding.cell
                    && (!self.record_declaration(binding.formal)
                        || self.record_formal_native(binding.formal).is_some())
            })
            .map(|binding| {
                // A column formal's native value follows the declared formals.
                match self.record_formal_native(binding.formal) {
                    Some(native) => self.model.funcs[template]
                        .formals
                        .iter()
                        .position(|formal| formal.native_value == Some(native)),
                    None => formals
                        .iter()
                        .position(|(formal, _)| *formal == binding.formal),
                }
                .ok_or_else(|| {
                    format!(
                        "record `ref` formal `{}` is not a formal of `{}`",
                        self.node(binding.formal).name,
                        self.node(task).name
                    )
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut function = self.model.funcs[template].clone();
        function.c_name = format!(
            "{}__spec{}",
            function.c_name,
            self.task_specializations.len()
        );
        function.inline_expanded = false;
        function.bound_native_refs = bound_native_refs;
        for index in &watched {
            let formal = function
                .formals
                .get_mut(*index)
                .ok_or("watched record formal is out of range")?;
            formal.record_marker = true;
        }
        for binding in records.iter().filter(|binding| binding.cell) {
            self.record_ref_cell_formal(&mut function, inst, &formals, binding.formal)?;
        }
        let ir = self.model.funcs.len();
        self.model.funcs.push(function);
        self.task_specializations.insert(key, ir);
        self.pending_specializations.push(PendingSpecialization {
            ir,
            task,
            inst,
            statics,
            records,
            watched,
        });
        Ok(ir)
    }

    /// Turn the column-form formal `formal` of a specialization into a `ref`
    /// of the record image, or of a native element when the record has no
    /// image: its own slot takes the reference and its other columns and
    /// native value leave the signature.
    fn record_ref_cell_formal(
        &mut self,
        function: &mut crate::sim::ir::IrFunc,
        inst: NodeId,
        formals: &[(NodeId, bool)],
        formal: NodeId,
    ) -> Result<(), String> {
        let position = formals
            .iter()
            .position(|(declared, _)| *declared == formal)
            .ok_or("record `ref` formal is not a declared formal")?;
        let columns = self.record_formal_columns(formal);
        let native = self.record_formal_native(formal);
        let mut index = 0;
        function.formals.retain(|entry| {
            let declared = index < formals.len();
            index += 1;
            declared
                || !(entry
                    .fixed_array
                    .is_some_and(|array| columns.contains(&array))
                    || (entry.native_value.is_some() && entry.native_value == native))
        });
        let width = self.fixed_value_width(formal);
        let value = if width.is_none() {
            Some(self.record_ref_native_value(inst, formal)?)
        } else {
            None
        };
        let slot = &mut function.formals[position];
        slot.fixed_array = None;
        slot.native_value = value;
        slot.width = width.unwrap_or(0);
        if width.is_some() {
            slot.fixed_shape = self.fixed_formal_shape(formal)?;
            slot.fixed_default = self.fixed_default_literal(formal);
        }
        Ok(())
    }

    fn emit_func_task_with(
        &mut self,
        path: &str,
        inst: NodeId,
        ft: NodeId,
        specialization: Option<&PendingSpecialization>,
    ) -> Result<(), String> {
        self.emit_func_task_with_unlocated(path, inst, ft, specialization)
            .map_err(|error| self.locate_error(ft, error))
    }

    /// [`Self::emit_func_task_with`] before its failure is located.
    fn emit_func_task_with_unlocated(
        &mut self,
        path: &str,
        inst: NodeId,
        ft: NodeId,
        specialization: Option<&PendingSpecialization>,
    ) -> Result<(), String> {
        let automatic = matches!(
            self.kind(ft),
            NodeKind::FuncTask {
                automatic: true,
                ..
            }
        );
        let (is_task, ret, formals) = self.func_info(ft, inst)?;
        let ret_chandle = self.is_chandle_return(ft);
        let ret_string = self.is_string_return(ft);
        let (decl, _) = self.func_signature(ft, inst)?;
        let c_name = self
            .func_names
            .get(&ft)
            .cloned()
            .ok_or_else(|| format!("function `{}` has no C name", self.node(ft).name))?;
        let meta_ir =
            match specialization {
                Some(specialization) => specialization.ir,
                None => self.func_meta.get(&ft).map(|meta| meta.ir).ok_or_else(|| {
                    format!("function `{}` has no model entry", self.node(ft).name)
                })?,
            };
        if matches!(self.kind(ft), NodeKind::FuncTask { is_pure: true, .. }) {
            // Pure virtual methods have no executable source body. Keep a
            // typed fallback so the virtual dispatcher has a linkable target
            // for an invalid abstract-object call; valid concrete objects
            // always select an overriding implementation instead.
            self.model.funcs[meta_ir].body = vec![IrStmt::Return { value: None }];
            return Ok(());
        }
        let has_ret = ret.is_some() || ret_chandle || ret_string;
        // Slang binds an assignment to the function name directly to the
        // subroutine symbol; that symbol is the return-storage identity.
        let ret_var = (has_ret
            || self.nonflatten_function(ft)
            || self.record_return(ft)
            || self.native_return(ft)
            || self.container_return(ft)
            || self.real_array_return(ft))
        .then_some(ft);
        self.bind_native_function(inst, ft);
        self.record_ref_markers.clear();
        if let Some(specialization) = specialization {
            self.bind_record_refs(&specialization.records, inst)?;
            let formals = self.func_formals(ft);
            self.record_ref_markers.extend(
                specialization
                    .watched
                    .iter()
                    .map(|index| (formals[*index].0, *index)),
            );
        }
        self.bind_container_function(inst, ft);
        let body = self
            .func_body(ft)
            .ok_or_else(|| format!("function `{}` without a body", self.node(ft).name))?;
        if self.node_has_stack_backed_subroutine_nba(body, ft, automatic) {
            let kind = if is_task { "task" } else { "function" };
            return Err(format!(
                "nonblocking assignment in {kind} `{}` targets stack-backed input/formal/local storage which cannot outlive the call",
                self.node(ft).name
            ));
        }

        // The all-X return value used by the recursion guard.
        let ret_x = match ret {
            Some((w, s, two_state, _shortreal)) if w > 0 => format!(
                "{}({w}, {})",
                if two_state { "sv4_zero" } else { "sv4_x" },
                s as u8
            ),
            Some((_, _, _, _)) => "0.0".to_owned(),
            None => String::new(),
        };
        let guard = if has_ret {
            format!(
                "if (depth >= {LLG_MAX_FUNC_DEPTH}) {{\n        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, \"recursion limit exceeded in %s\", \"{c_name}\");\n        return {ret_x};\n    }}\n"
            )
        } else {
            format!(
                "if (depth >= {LLG_MAX_FUNC_DEPTH}) {{\n        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, \"recursion limit exceeded in %s\", \"{c_name}\");\n        return;\n    }}\n"
            )
        };

        let mut locals: HashMap<NodeId, (String, u32, bool, bool, bool)> = HashMap::new();
        let mut chandle_locals: HashMap<NodeId, String> = HashMap::new();
        let mut process_locals: HashMap<NodeId, String> = HashMap::new();
        let mut local_seq = 0usize;
        let local_prefix = format!("_f{}_{}_", inst.index(), ft.index());
        self.collect_func_locals(
            body,
            &mut locals,
            &mut chandle_locals,
            &mut process_locals,
            &mut local_seq,
            &local_prefix,
        )?;
        // Pattern variables are lexical temporaries owned by a conditional
        // predicate, so Slang does not expose them as declaration statements
        // for the ordinary local walk. Give automatic `.name` bindings the
        // same per-activation storage as source-declared integral locals.
        let pattern_targets = self.conditional_pattern_targets(body);
        // String pattern variables are activation string locals written when
        // their pattern matches, as in processes (SIM-007).
        let mut string_pattern_targets = Vec::new();
        for target in &pattern_targets {
            // A case item's pattern variable is also a declaration of the
            // ordinary local walk; a string one is still a string local.
            if matches!(self.kind(*target), NodeKind::Var { ty } if ty.kind == "string") {
                locals.remove(target);
                string_pattern_targets.push(*target);
                continue;
            }
            if locals.contains_key(target) {
                continue;
            }
            // Bindings of values beyond packed capacity (column-layout
            // records and descriptor arrays) get lexical column storage
            // where the pattern is tested.
            if self.column_binding_target(*target) {
                continue;
            }
            let ty = match self.kind(*target) {
                NodeKind::Var { ty } | NodeKind::Array { ty } => ty,
                other => {
                    return Err(format!(
                        "unsupported conditional pattern binding `{}` (node kind {other:?})",
                        self.node(*target).name
                    ));
                }
            };
            if is_real_kind(&ty.kind) {
                let name = format!("{local_prefix}_l{local_seq}");
                local_seq += 1;
                locals.insert(*target, (name, 0, false, false, ty.kind == "shortreal"));
                continue;
            }
            if is_handle_kind(&ty.kind) {
                return Err(format!(
                    "conditional pattern binding `{}` of a handle type in a subroutine is not supported",
                    self.node(*target).name
                ));
            }
            let width = self
                .fixed_value_width(*target)
                .or(ty.width)
                .ok_or_else(|| {
                    format!(
                        "conditional pattern binding `{}` has no resolved width",
                        self.node(*target).name
                    )
                })?;
            if width > LLG_MAX_WIDTH {
                return Err(format!(
                    "conditional pattern binding `{}` is {width} bits wide; the runtime supports at most {LLG_MAX_WIDTH}",
                    self.node(*target).name
                ));
            }
            let signed = self
                .query_descriptor(*target)
                .map_or(ty.signed, |descriptor| descriptor.info.signed);
            let two_state = self.db.is_two_state_type(*target) || is_two_state_kind(&ty.kind);
            let name = format!("{local_prefix}_l{local_seq}");
            local_seq += 1;
            locals.insert(*target, (name, width, signed, two_state, false));
        }
        let vpi_automatics = if automatic {
            self.vpi_automatics(ft, body, &formals, &locals, &chandle_locals)
        } else {
            Vec::new()
        };
        let mut declaration_initializers = HashMap::new();
        self.collect_subroutine_decl_initializers(body, &mut declaration_initializers);
        let local_ids = sorted_node_ids(&locals);
        let chandle_local_ids = sorted_node_ids(&chandle_locals);
        let process_local_ids = sorted_node_ids(&process_locals);

        // Function-name return variable → `_ret` local.
        let ret_ctx = match (ret, ret_var) {
            (Some((w, s, two_state, shortreal)), Some(rv)) => Some(RetCtx {
                c_name: "_ret".to_string(),
                width: w,
                signed: s,
                two_state,
                shortreal,
                node: Some(rv),
            }),
            _ => None,
        };

        let mut arg_read: HashMap<NodeId, ArgMap> = HashMap::new();
        let mut arg_ir: HashMap<NodeId, IrExpr> = HashMap::new();
        let mut arg_write: HashMap<NodeId, String> = HashMap::new();
        let mut arg_lhs: HashMap<NodeId, Lhs> = HashMap::new();
        let mut const_refs: HashSet<NodeId> = HashSet::new();
        let mut const_ref_lhs = HashMap::new();
        let mut arg_dependencies: HashMap<NodeId, Vec<IrDependency>> = HashMap::new();
        let mut persistent = HashMap::new();
        let mut static_local_signals = HashMap::new();
        let mut chandle_read = HashMap::new();
        let mut chandle_write = HashMap::new();
        let mut process_read = HashMap::new();
        let mut process_write = HashMap::new();
        let mut string_read = HashMap::new();
        let mut string_write = HashMap::new();
        let mut string_addr = HashMap::new();
        let mut static_input_copies = Vec::new();
        let mut shared_outputs = Vec::new();
        let mut callback_private_formal_copies = Vec::new();
        let mut event_args: HashMap<NodeId, IrEventRef> = HashMap::new();

        // A static fixed-value local has persistent storage for the whole
        // simulation. Model it as an ordinary hidden signal so function-body
        // accesses and legal hierarchical continuous assignments share the
        // same typed storage. Automatic locals and native-object locals keep
        // their existing activation/subprogram storage.
        for local in local_ids.iter().copied() {
            let (_, width, signed, two_state, shortreal) = &locals[&local];
            if self.db.variable_lifetime(local) != VariableLifetime::Static {
                continue;
            }
            let (NodeKind::Var { ty } | NodeKind::Array { ty }) = self.kind(local) else {
                continue;
            };
            if ty.kind == "string" || is_handle_kind(&ty.kind) || ty.kind == "event" {
                continue;
            }
            if let Some(info) = self.static_task_locals.get(&(inst, local)).cloned() {
                self.insert_sig_global(local, info.clone());
                persistent.insert(local, info.clone());
                static_local_signals.insert(local, info);
                continue;
            }
            let real = is_real_kind(&ty.kind);
            let info = SignalInfo {
                global: format!("S_f{}_l{}", inst.index(), local.index()),
                width: *width,
                signed: *signed,
                two_state: *two_state,
                real,
                shortreal: *shortreal,
                net_driver: None,
                ir: self.model.signals.len(),
            };
            self.model.signals.push(IrSignal {
                fixed_default: self.fixed_default_literal(local),
                c_name: info.global.clone(),
                hdl_name: None,
                ty: if real {
                    IrType::Real {
                        shortreal: info.shortreal,
                    }
                } else {
                    IrType::Packed {
                        width: info.width,
                        signed: info.signed,
                        two_state: info.two_state,
                    }
                },
                net_driver: None,
                net_alias: Vec::new(),
                alias: None,
                omit: false,
            });
            self.signals.push(info.clone());
            self.insert_sig_global(local, info.clone());
            persistent.insert(local, info.clone());
            if !matches!(self.kind(local), NodeKind::Array { .. }) {
                self.wave_subroutine_statics.push((local, info.ir));
            }
            static_local_signals.insert(local, info);
        }
        // A statically allocated numeric function result normally uses the
        // emitter's persistent `_ret` cell. If hierarchy exposes that result
        // as an assignment target or a user-defined `ref` actual, register
        // the same storage as a hidden signal so reads and writes share one
        // owner.
        let mut result_written_outside = false;
        let static_return_signal = if !automatic {
            let return_variable = self
                .node(ft)
                .children
                .iter()
                .copied()
                .find(|child| matches!(self.kind(*child), NodeKind::Var { .. }))
                .filter(|variable| self.db.variable_lifetime(*variable) == VariableLifetime::Static)
                .filter(|variable| {
                    result_written_outside = self.static_return_requires_signal(*variable);
                    self.vpi_return_signals || result_written_outside
                });
            match (return_variable, ret) {
                (Some(return_variable), Some((width, signed, two_state, shortreal))) => {
                    let real = width == 0;
                    let info = SignalInfo {
                        // Reuse the persistent return cell's emitted name;
                        // the typed IR link prevents a second declaration.
                        global: format!("_llg_ret_{meta_ir}"),
                        width,
                        signed,
                        two_state,
                        real,
                        shortreal,
                        net_driver: None,
                        ir: self.model.signals.len(),
                    };
                    self.model.signals.push(IrSignal {
                        fixed_default: self
                            .fixed_default_literal(return_variable)
                            .or_else(|| self.fixed_default_literal(ft)),
                        c_name: info.global.clone(),
                        hdl_name: None,
                        ty: if real {
                            IrType::Real { shortreal }
                        } else {
                            IrType::Packed {
                                width,
                                signed,
                                two_state,
                            }
                        },
                        net_driver: None,
                        net_alias: Vec::new(),
                        alias: None,
                        omit: false,
                    });
                    self.signals.push(info.clone());
                    self.insert_sig_global(return_variable, info.clone());
                    self.wave_subroutine_statics
                        .push((return_variable, info.ir));
                    persistent.insert(return_variable, info.clone());
                    persistent.insert(ft, info.clone());
                    Some(info)
                }
                _ => None,
            }
        } else {
            None
        };
        for local in chandle_local_ids.iter().copied() {
            let name = &chandle_locals[&local];
            if self.db.variable_lifetime(local) == VariableLifetime::Static {
                let object = if let Some(object) =
                    self.static_task_chandle_locals.get(&(inst, local)).copied()
                {
                    object
                } else {
                    let object = self.model.objects.len();
                    self.model.objects.push(crate::sim::ir::IrObject {
                        c_name: format!("O_f{}_l{}", inst.index(), local.index()),
                        ty: crate::sim::ir::IrObjectType::Chandle,
                        initial: None,
                    });
                    self.static_task_chandle_locals
                        .insert((inst, local), object);
                    object
                };
                // Mailboxes use the same native pointer storage as other
                // handles, but their declaration initializer must construct
                // a runtime mailbox before the first function call.  Queue
                // it with the other model-time mailbox initializers instead
                // of silently dropping it with ordinary static handles.
                if self.is_mailbox_expr(path, local) {
                    if let Some(initializer) = self.db.var_initializer(local) {
                        self.reserve_initializer_order(local);
                        self.mailbox_object_initializers.push((
                            local,
                            object,
                            initializer,
                            path.to_owned(),
                        ));
                    }
                } else if matches!(
                    self.kind(local),
                    NodeKind::Var { ty } if ty.type_name.as_deref() == Some("semaphore")
                ) && !self.object_globals.contains_key(&local)
                {
                    // A static semaphore constructs once in the static
                    // schedule, like a module semaphore.
                    self.object_globals.insert(local, object);
                    if let Some(initializer) = self.db.var_initializer(local) {
                        self.reserve_initializer_order(local);
                        self.semaphore_initializers.push((
                            local,
                            object,
                            initializer,
                            path.to_owned(),
                        ));
                    }
                } else if self.block_native_type(local).is_some()
                    && !self.object_globals.contains_key(&local)
                {
                    // A static class, chandle or virtual-interface handle
                    // initializes once in the static schedule, like a static
                    // block handle (SV 6.21, 10.5), never on first call.
                    // The declaration identity resolves its object there.
                    self.object_globals.insert(local, object);
                    if let Some(initializer) = self.db.var_initializer(local) {
                        self.reserve_initializer_order(local);
                        self.block_native_initializers
                            .push((local, initializer, path.to_owned()));
                    }
                }
                chandle_read.insert(local, IrChandleExpr::Read(object));
                chandle_write.insert(local, ChandleTarget::Object(object));
            } else {
                chandle_read.insert(local, IrChandleExpr::LocalRead(name.clone()));
                chandle_write.insert(local, ChandleTarget::Local(name.clone()));
            }
        }
        for local in process_local_ids {
            let name = &process_locals[&local];
            if self.fork_shared(local) {
                // Fork branches share it through an opaque frame slot
                // (`ChandleDeclareShared`), which holds pinned identities.
                chandle_read.insert(local, IrChandleExpr::LocalRead(name.clone()));
                chandle_write.insert(local, ChandleTarget::Local(name.clone()));
                continue;
            }
            process_read.insert(
                local,
                crate::sim::ir::IrProcessExpr::LocalRead(name.clone()),
            );
            process_write.insert(local, ProcessTarget::Local(name.clone()));
        }
        for local in local_ids.iter().copied() {
            let (name, ..) = &locals[&local];
            if matches!(self.kind(local), NodeKind::Var { ty } if ty.kind == "string") {
                // A waiting task's static string is a model object, which a
                // coroutine body may address; other locals are subroutine
                // cells.
                if let Some(object) = self.static_string_task_locals.get(&(inst, local)) {
                    let object_name = self.model.objects[*object].c_name.clone();
                    string_read.insert(local, IrStringExpr::Read(*object));
                    string_write.insert(local, object_name.clone());
                    string_addr.insert(local, object_name);
                    continue;
                }
                string_read.insert(local, IrStringExpr::LocalRead(name.clone()));
                string_write.insert(local, name.clone());
                string_addr.insert(local, name.clone());
            }
        }
        let event_formals = self.event_read_formals(body);
        for (idx, (io, is_out)) in formals.iter().enumerate() {
            // A container formal that a fork branch names is copied into a
            // shared frame at entry (SV 9.3.2, 13.3); see
            // `IrFormal::shared_local`.
            if automatic && self.is_subroutine_container(*io) && self.fork_shared(*io) {
                if let Some(container) = self.container_globals.get(io).map(|info| info.ir) {
                    self.shared_locals.insert(*io);
                    shared_outputs.push((
                        idx,
                        crate::sim::ir::shared_container_capture_name(container),
                    ));
                }
            }
            // A by-value native record formal that a fork branch names is
            // copied into a shared frame at entry the same way, so branches
            // alias it like a shared record local (SIM-010).
            if automatic && self.fork_shared(*io) {
                if let Some(value) = self
                    .native_roots
                    .get(io)
                    .copied()
                    .filter(|value| self.model.native_values[*value].activation)
                {
                    self.shared_locals.insert(*io);
                    shared_outputs.push((idx, crate::sim::ir::shared_native_capture_name(value)));
                }
            }
            // An array formal that a detached fork branch names is copied
            // into a frame of its own at entry, which the branch shares like
            // a declared array (`IrStmt::FixedArraySharedDeclare`), and an
            // output is copied back at return. A `ref` formal cannot reach a
            // detached branch (9.3.2).
            if automatic && !self.is_ref_formal(*io) && self.fork_shared(*io) {
                if let Some(array) = self
                    .real_formal_array(*io)
                    .or_else(|| self.fixed_formal_array(*io))
                    .filter(|array| self.model.arrays[*array].activation)
                {
                    self.shared_locals.insert(*io);
                    shared_outputs.push((idx, crate::sim::ir::fixed_array_capture_name(array)));
                }
            }
            if self.fixed_formal_array(*io).is_some()
                || self.is_native_declaration(*io)
                || self.is_subroutine_container(*io)
                || self.real_formal_array(*io).is_some()
            {
                continue;
            }
            if matches!(self.kind(*io), NodeKind::FuncArg { ty, .. } if ty.kind == "event") {
                // A by-value input event formal is the activation's own
                // handle to the object the caller named; output, inout and
                // ref formals bind the caller's handle storage
                // (`IrCallArg::EventAddr`).
                event_args.insert(*io, IrEventRef::Formal(idx));
                continue;
            }
            if matches!(self.kind(*io), NodeKind::FuncArg { ty, .. } if is_handle_kind(&ty.kind)) {
                let is_ref = matches!(
                    self.kind(*io),
                    NodeKind::FuncArg {
                        direction: DbDirection::Ref,
                        ..
                    }
                );
                let const_ref = matches!(
                    self.kind(*io),
                    NodeKind::FuncArg {
                        direction: DbDirection::Ref,
                        const_ref: true,
                        ..
                    }
                );
                if !is_ref
                    && !*is_out
                    && automatic
                    && self.is_process_formal(*io)
                    && self.fork_shared(*io)
                {
                    // Shared with fork branches through an opaque frame slot,
                    // which holds a pinned identity (plain handle storage).
                    let name = format!("_llg_shared_formal_{idx}");
                    self.shared_locals.insert(*io);
                    static_input_copies.push(IrStmt::Object(Box::new(
                        crate::sim::ir::IrObjectStmt::ChandleDeclareShared(
                            name.clone(),
                            Some(IrChandleExpr::PinnedProcess(Box::new(
                                crate::sim::ir::IrProcessExpr::FormalRead(idx),
                            ))),
                        ),
                    )));
                    chandle_read.insert(*io, IrChandleExpr::LocalRead(name.clone()));
                    chandle_write.insert(*io, ChandleTarget::Local(name));
                    continue;
                }
                if !is_ref && !*is_out && automatic && self.is_process_formal(*io) {
                    // A by-value process formal borrows the caller's counted
                    // handle for the activation; reads retain their copies.
                    process_read.insert(*io, crate::sim::ir::IrProcessExpr::FormalRead(idx));
                    chandle_read.insert(*io, IrChandleExpr::FormalRead(idx));
                    continue;
                }
                if is_ref && self.is_process_formal(*io) {
                    // A `ref` process formal aliases the caller's counted
                    // slot (see `process_formal_binding`): writes retain.
                    process_read.insert(
                        *io,
                        crate::sim::ir::IrProcessExpr::Handle(Box::new(IrChandleExpr::FormalRead(
                            idx,
                        ))),
                    );
                    chandle_read.insert(*io, IrChandleExpr::FormalRead(idx));
                    if !const_ref {
                        process_write.insert(*io, ProcessTarget::Local(format!("*r{idx}")));
                    }
                    continue;
                }
                if !is_ref && *is_out && self.fork_shared(*io) {
                    // A shared handle output: the emitter creates the cell
                    // from `*o{idx}` and copies it back at return, as for a
                    // shared string output. A process output is a pinned
                    // identity like any handle output. A static subroutine's
                    // handle output is its `*o{idx}` parameter too, so it
                    // shares the same way.
                    let name = format!("_llg_shared_formal_{idx}");
                    self.shared_locals.insert(*io);
                    chandle_read.insert(*io, IrChandleExpr::LocalRead(name.clone()));
                    chandle_write.insert(*io, ChandleTarget::Local(name.clone()));
                    shared_outputs.push((idx, name));
                    continue;
                }
                if !is_ref && !*is_out && automatic && self.fork_shared(*io) {
                    // Shared with a fork branch like a handle local (SV 9.3.2,
                    // 13.3): copied into an opaque frame slot at entry.
                    let name = format!("_llg_shared_formal_{idx}");
                    self.shared_locals.insert(*io);
                    static_input_copies.push(IrStmt::Object(Box::new(
                        crate::sim::ir::IrObjectStmt::ChandleDeclareShared(
                            name.clone(),
                            Some(IrChandleExpr::FormalRead(idx)),
                        ),
                    )));
                    chandle_read.insert(*io, IrChandleExpr::LocalRead(name.clone()));
                    chandle_write.insert(*io, ChandleTarget::Local(name));
                    continue;
                }
                if !is_ref && !*is_out {
                    if let Some(object) = (!automatic)
                        .then(|| self.static_chandle_formals.get(&(inst, *io)).copied())
                        .flatten()
                    {
                        chandle_read.insert(*io, IrChandleExpr::Read(object));
                        chandle_write.insert(*io, ChandleTarget::Object(object));
                        // A process formal's copy outlives the call in the
                        // static object, so it holds a pinned identity.
                        let value = if self.is_process_formal(*io) {
                            IrChandleExpr::PinnedProcess(Box::new(
                                crate::sim::ir::IrProcessExpr::FormalRead(idx),
                            ))
                        } else {
                            IrChandleExpr::FormalRead(idx)
                        };
                        static_input_copies.push(IrStmt::Object(Box::new(
                            crate::sim::ir::IrObjectStmt::ChandleAssign(object, value),
                        )));
                        continue;
                    }
                }
                {
                    // An event evaluator copies a by-value handle formal from
                    // the activation local the callee binds it to.
                    chandle_read.insert(
                        *io,
                        if !is_ref && !*is_out && event_formals.contains(io) {
                            IrChandleExpr::LocalRead(format!("a{idx}"))
                        } else {
                            IrChandleExpr::FormalRead(idx)
                        },
                    );
                    if !const_ref {
                        let target = if is_ref {
                            format!("*r{idx}")
                        } else if *is_out {
                            format!("*o{idx}")
                        } else {
                            format!("a{idx}")
                        };
                        chandle_write.insert(*io, ChandleTarget::Local(target));
                    }
                }
                continue;
            }
            if matches!(self.kind(*io), NodeKind::FuncArg { ty, .. } if ty.kind == "string") {
                let is_ref = matches!(
                    self.kind(*io),
                    NodeKind::FuncArg {
                        direction: DbDirection::Ref,
                        ..
                    }
                );
                let const_ref = matches!(
                    self.kind(*io),
                    NodeKind::FuncArg {
                        const_ref: true,
                        ..
                    }
                );
                if is_ref {
                    string_read.insert(*io, IrStringExpr::FormalRead(idx));
                    string_addr.insert(*io, format!("*r{idx}"));
                    if !const_ref {
                        string_write.insert(*io, format!("*r{idx}"));
                    }
                } else if let Some(object) = (!automatic)
                    .then(|| self.static_string_formals.get(&(inst, *io)).copied())
                    .flatten()
                {
                    let name = self.model.objects[object].c_name.clone();
                    string_read.insert(*io, IrStringExpr::Read(object));
                    string_write.insert(*io, name.clone());
                    string_addr.insert(*io, name);
                    if !*is_out {
                        static_input_copies.push(IrStmt::Object(Box::new(
                            IrObjectStmt::StringAssign(object, IrStringExpr::FormalRead(idx)),
                        )));
                    }
                } else if automatic && *is_out && self.fork_shared(*io) {
                    // A shared string output: the emitter creates the cell
                    // from `*o{idx}` and copies it back at return.
                    let name = format!("_llg_shared_formal_{idx}");
                    locals.insert(*io, (name.clone(), 0, false, true, false));
                    self.shared_locals.insert(*io);
                    string_read.insert(*io, IrStringExpr::LocalRead(name.clone()));
                    string_write.insert(*io, name.clone());
                    string_addr.insert(*io, name.clone());
                    shared_outputs.push((idx, name));
                } else if automatic && !*is_out && self.fork_shared(*io) {
                    // Shared with a detached fork branch like a packed input
                    // formal (SV 9.3.2, 13.3).
                    let name = format!("_llg_shared_formal_{idx}");
                    locals.insert(*io, (name.clone(), 0, false, true, false));
                    self.shared_locals.insert(*io);
                    static_input_copies.push(IrStmt::SharedString {
                        name: name.clone(),
                        init: Some(IrStringExpr::FormalRead(idx)),
                        observed: self.native_observed(*io, inst),
                    });
                    string_read.insert(*io, IrStringExpr::LocalRead(name.clone()));
                    string_write.insert(*io, name.clone());
                    string_addr.insert(*io, name);
                } else {
                    // An event evaluator copies a by-value string formal from the
                    // activation local the callee binds it to.
                    string_read.insert(
                        *io,
                        if !*is_out && event_formals.contains(io) {
                            IrStringExpr::LocalRead(format!("a{idx}"))
                        } else {
                            IrStringExpr::FormalRead(idx)
                        },
                    );
                    string_write.insert(
                        *io,
                        if *is_out {
                            format!("*o{idx}")
                        } else {
                            format!("a{idx}")
                        },
                    );
                    string_addr.insert(
                        *io,
                        if *is_out {
                            format!("*o{idx}")
                        } else {
                            format!("a{idx}")
                        },
                    );
                }
                continue;
            }
            let (w, s, two_state, _real, _shortreal) = match self.kind(*io) {
                NodeKind::FuncArg { ty, .. } => {
                    if is_real_kind(&ty.kind) {
                        (0, false, false, true, ty.kind == "shortreal")
                    } else if let Some(w) = self.formal_value_width(*io) {
                        if w > LLG_MAX_WIDTH {
                            return Err(format!(
                                "formal `{}` of `{c_name}` is {w} bits wide; the runtime \
                             maximum supported width is {LLG_MAX_WIDTH}",
                                self.node(*io).name
                            ));
                        }
                        (
                            w,
                            ty.signed,
                            self.db.is_two_state_type(*io) || is_two_state_kind(&ty.kind),
                            false,
                            false,
                        )
                    } else {
                        match ty.width {
                            Some(w) if w <= LLG_MAX_WIDTH => (
                                w,
                                ty.signed,
                                self.db.is_two_state_type(*io) || is_two_state_kind(&ty.kind),
                                false,
                                false,
                            ),
                            Some(w) => {
                                return Err(format!(
                                    "formal `{}` of `{c_name}` is {w} bits wide; the runtime \
                             maximum supported width is {LLG_MAX_WIDTH}",
                                    self.node(*io).name
                                ))
                            }
                            None => {
                                return Err(match self.unrepresented_storage_reason(*io) {
                                    Some(reason) => format!(
                                        "formal `{}` of `{c_name}`: {reason}",
                                        self.node(*io).name
                                    ),
                                    None => format!(
                                        "formal `{}` of `{c_name}` has no width",
                                        self.node(*io).name
                                    ),
                                })
                            }
                        }
                    }
                }
                _ => unreachable!("formal kind"),
            };
            let (is_ref, const_ref) = match self.kind(*io) {
                NodeKind::FuncArg {
                    direction: DbDirection::Ref,
                    const_ref,
                    ..
                } => (true, *const_ref),
                _ => (false, false),
            };
            if is_ref {
                arg_ir.insert(*io, formal_read_expr(idx, w, s));
                arg_read.insert(
                    *io,
                    ArgMap {
                        width: w,
                        signed: s,
                        two_state,
                    },
                );
                if const_ref {
                    const_refs.insert(*io);
                } else {
                    arg_lhs.insert(
                        *io,
                        Lhs::Ref {
                            addr: format!("r{idx}"),
                            width: w,
                            signed: s,
                            two_state,
                            const_ref: false,
                        },
                    );
                }
                continue;
            }
            if let Some(storage) = (!automatic)
                .then(|| self.static_formals.get(&(inst, *io)).cloned())
                .flatten()
            {
                arg_write.insert(*io, format!("&{}", storage.global));
                persistent.insert(*io, storage.clone());
                arg_ir.insert(*io, sig_read_expr_full(&storage));
                arg_read.insert(
                    *io,
                    ArgMap {
                        width: w,
                        signed: s,
                        two_state,
                    },
                );
                if !*is_out {
                    let lhs = IrLhs::Whole(storage.ir);
                    callback_private_formal_copies.push((storage.ir, idx));
                    static_input_copies.push(IrStmt::Assign {
                        lhs: lhs.clone(),
                        rhs: apply_lhs_assignment_context(
                            &self.model,
                            &lhs,
                            formal_read_expr(idx, w, s),
                        ),
                        nba: false,
                    });
                }
            } else if automatic && *is_out && self.fork_shared(*io) {
                // An output or inout formal shared with a detached branch
                // starts from the caller's value cell, lives in a shared
                // frame cell during the activation and is copied back to
                // `o{idx}` when the subroutine returns (SV 13.3, 9.3.2). The
                // emitter creates the cell (`IrFormal::shared_local`).
                let name = format!("_llg_shared_formal_{idx}");
                let shortreal = matches!(
                    self.kind(*io),
                    NodeKind::FuncArg { ty, .. } if ty.kind == "shortreal"
                );
                locals.insert(*io, (name.clone(), w, s, two_state, shortreal));
                self.shared_locals.insert(*io);
                shared_outputs.push((idx, name));
                arg_read.insert(
                    *io,
                    ArgMap {
                        width: w,
                        signed: s,
                        two_state,
                    },
                );
            } else if *is_out {
                arg_write.insert(*io, format!("o{idx}"));
                arg_ir.insert(*io, formal_read_expr(idx, w, s));
                arg_read.insert(
                    *io,
                    ArgMap {
                        width: w,
                        signed: s,
                        two_state,
                    },
                );
            } else if automatic && self.fork_shared(*io) {
                // An input formal that a detached fork branch names is one
                // variable shared with the branch (SV 9.3.2, 13.3): the
                // activation copies the argument into a shared frame cell at
                // entry and the body uses it as a local.
                let name = format!("_llg_shared_formal_{idx}");
                let shortreal = matches!(
                    self.kind(*io),
                    NodeKind::FuncArg { ty, .. } if ty.kind == "shortreal"
                );
                locals.insert(*io, (name.clone(), w, s, two_state, shortreal));
                self.shared_locals.insert(*io);
                static_input_copies.push(IrStmt::SharedLocal {
                    name,
                    width: w,
                    signed: s,
                    two_state,
                    init: Some(Box::new(formal_read_expr(idx, w, s))),
                });
                arg_read.insert(
                    *io,
                    ArgMap {
                        width: w,
                        signed: s,
                        two_state,
                    },
                );
            } else {
                // Input formal: a by-value C parameter.  Writing an input
                // formal is legal SystemVerilog (it is a local copy), so the
                // parameter itself is also a valid write target.
                arg_write.insert(*io, format!("&a{idx}"));
                arg_ir.insert(*io, formal_read_expr(idx, w, s));
                arg_read.insert(
                    *io,
                    ArgMap {
                        width: w,
                        signed: s,
                        two_state,
                    },
                );
            }
        }
        // A specialization reads and writes the bound actual directly and
        // waits on its dependencies.
        for bound in specialization.iter().flat_map(|spec| &spec.statics) {
            arg_ir.insert(bound.formal, bound.read.clone());
            arg_dependencies.insert(bound.formal, bound.dependencies.clone());
            if bound.const_ref {
                const_ref_lhs.insert(bound.formal, Lhs::Canonical(bound.lhs.clone()));
            } else {
                arg_lhs.insert(bound.formal, Lhs::Canonical(bound.lhs.clone()));
            }
        }
        if ret_chandle {
            let return_var = ret_var.ok_or_else(|| {
                format!(
                    "chandle function `{}` has no return variable",
                    self.node(ft).name
                )
            })?;
            chandle_read.insert(return_var, IrChandleExpr::LocalRead("_ret".to_string()));
            chandle_write.insert(return_var, ChandleTarget::Local("_ret".to_string()));
        }
        if ret_string {
            let return_var = ret_var.ok_or_else(|| {
                format!(
                    "string function `{}` has no return variable",
                    self.node(ft).name
                )
            })?;
            string_read.insert(
                return_var,
                crate::sim::ir::IrStringExpr::LocalRead("_ret".to_string()),
            );
            string_write.insert(return_var, "_ret".to_string());
            string_addr.insert(return_var, "_ret".to_string());
        }

        let func_ctx = FuncCtx {
            name: self.node(ft).name.clone(),
            is_task,
            class_receiver: self
                .class_nodes
                .get(&inst)
                .filter(|_| {
                    !matches!(
                        self.kind(ft),
                        NodeKind::FuncTask {
                            is_static: true,
                            ..
                        }
                    )
                })
                .map(|_| IrChandleExpr::LocalRead("_this".to_owned())),
            ret: ret_ctx.clone(),
            arg_read,
            arg_ir,
            event_args,
            arg_dependencies,
            arg_write,
            arg_lhs,
            const_refs,
            const_ref_lhs,
            persistent,
            chandle_read,
            chandle_write,
            process_read,
            process_write,
            string_read,
            string_write,
            string_addr,
            locals: locals.clone(),
            ret_node: ret_var,
            def_node: Some(ft),
        };
        self.cur_fn_ir = Some(meta_ir);
        // Lower the body under the function context; the guard, `_ret`
        // declaration and locals are rendered by the backend from the
        // `IrFunc` metadata.
        let pattern_decls = pattern_targets
            .iter()
            .filter(|target| self.db.variable_lifetime(**target) == VariableLifetime::Automatic)
            .filter_map(|target| locals.get(target))
            .map(
                |(name, width, signed, two_state, _shortreal)| IrStmt::DeclLocal {
                    name: name.clone(),
                    width: *width,
                    signed: *signed,
                    two_state: *two_state,
                    // A real pattern variable (width 0) starts at 0.0.
                    init: (*width == 0).then(|| Box::new(real_literal_expr(0.0))),
                },
            )
            .collect::<Vec<_>>();
        let mut pattern_decls = pattern_decls;
        for target in string_pattern_targets {
            pattern_decls.push(IrStmt::DeclString {
                name: self.pattern_string_local(target),
                init: None,
            });
        }
        let (mut body_stmts, mut pre_fns) = {
            let mut ctx = EmitCtx::new(
                self,
                path.to_string(),
                inst,
                "depth + 1",
                Some(func_ctx),
                false,
            );
            let mut body_stmts = pattern_decls;
            body_stmts.extend(static_input_copies);
            if ctx.cg.is_event_return(ft) && ctx.cg.event_result_default_observable(ft, body) {
                // The result variable is an event variable, which starts as
                // a new synchronization object at each call (SV 6.17).
                let fresh = "_llg_event_result".to_owned();
                body_stmts.push(IrStmt::EventDeclare {
                    name: fresh.clone(),
                });
                body_stmts.push(IrStmt::Object(Box::new(IrObjectStmt::ChandleAssignLocal(
                    "_ret".to_owned(),
                    IrChandleExpr::EventObject(Box::new(IrEventRef::Captured(fresh))),
                ))));
            }
            if matches!(
                ctx.cg.kind(ft),
                NodeKind::FuncTask {
                    is_constructor: true,
                    ..
                }
            ) && !ctx.cg.node_contains_super_constructor(body)
            {
                body_stmts.extend(ctx.cg.lower_implicit_class_construction(
                    path,
                    inst,
                    IrChandleExpr::LocalRead("_this".to_owned()),
                )?);
            }
            // Covergroup block events (19.3): `begin` samples before the
            // first statement, `end` after the last one; a disable skips it.
            body_stmts.extend(ctx.cg.coverage_block_samples(ft, true)?);
            let end_samples = ctx.cg.coverage_block_samples(ft, false)?;
            if end_samples.is_empty() {
                body_stmts.extend(ctx.lower_stmt(body)?);
            } else {
                // A `return` ends the subroutine normally and samples too
                // (decision S44-D7).
                let exit = ctx.cg.new_fn_name(path, "cov_end");
                ctx.coverage_end_exit = Some(exit.clone());
                ctx.coverage_end_exit_used = false;
                let lowered = ctx.lower_stmt(body);
                ctx.coverage_end_exit = None;
                body_stmts.extend(lowered?);
                if ctx.coverage_end_exit_used {
                    body_stmts.push(IrStmt::Label(exit));
                }
                body_stmts.extend(end_samples);
            }
            let pre_fns = std::mem::take(&mut ctx.pre_fns);
            (body_stmts, pre_fns)
        };
        pre_fns.extend(std::mem::take(&mut self.pending_container_pre_fns));
        // Delay-free module tasks need the same declaration-level activation
        // as an inlined timed task. A class task gets it only when a
        // `disable` names it (SV 9.6.2): its activation identity is its
        // class, and other class tasks keep their bodies free of the scope.
        if is_task && (!self.class_nodes.contains_key(&inst) || self.task_is_disable_target(ft)) {
            body_stmts = vec![IrStmt::ActivationScope {
                target: self.activation_target(ft)?,
                exit: self.new_fn_name(path, "task_exit"),
                body: body_stmts,
            }];
        }
        let mut declaration_initializations = Vec::new();
        // Static subprogram initializers run in the model initialization
        // frame, not inside the function body, so a call they contain starts
        // at process recursion depth zero rather than this body's depth.
        self.depth_arg = "0".to_string();
        for local in local_ids.iter().copied() {
            let (c_name, width, signed, two_state, shortreal) = &locals[&local];
            if self.db.variable_lifetime(local) != VariableLifetime::Static {
                continue;
            }
            // A specialization only exists for a task that waits, whose
            // persistent locals are model signals initialized once with their
            // declaration; it must not initialize them again.
            if self.static_task_locals.contains_key(&(inst, local)) || specialization.is_some() {
                continue;
            }
            let initializer = self
                .db
                .var_initializer(local)
                .or_else(|| self.db.array_meta(local).and_then(|array| array.init))
                .or_else(|| declaration_initializers.get(&local).copied());
            let Some(initializer) = initializer else {
                continue;
            };
            if matches!(self.kind(local), NodeKind::Var { ty } if ty.kind == "string") {
                // Static string storage is a persistent model cell; its value
                // runs once in the static schedule (SV 6.21, 10.5).
                let value = self.lower_string(path, initializer).map_err(|cause| {
                    format!(
                        "static subprogram initializer for `{}` cannot be lowered: {cause}",
                        self.node(local).name
                    )
                })?;
                self.record_initializer_source(local, initializer);
                let identity = self.declaration_identity(local)?;
                let assignment = match self.static_string_task_locals.get(&(inst, local)) {
                    Some(object) => IrObjectStmt::StringAssign(*object, value),
                    None => IrObjectStmt::StringAssignLocal(c_name.clone(), value),
                };
                self.declaration_statements
                    .push((identity, IrStmt::Object(Box::new(assignment))));
                continue;
            }
            let initialization = self
                .lower_declaration_initializer(
                    path,
                    local,
                    initializer,
                    static_local_signals.get(&local).map_or_else(
                        || IrInitTarget::StaticLocal {
                            function: meta_ir,
                            name: c_name.clone(),
                        },
                        |storage| IrInitTarget::Signal(storage.ir),
                    ),
                    *width,
                    *signed,
                    *two_state,
                    *shortreal,
                )
                .map_err(|cause| {
                    format!(
                        "static subprogram initializer for `{}` cannot be lowered: {cause}",
                        self.node(local).name
                    )
                })?;
            declaration_initializations.push(initialization);
        }
        self.declaration_inits.extend(declaration_initializations);
        // Static descriptor-backed locals have persistent storage prepared by
        // `prepare_fixed_function`; their initializers use the module-array
        // descriptor transport and run once in the static schedule.
        if specialization.is_none() {
            self.queue_static_descriptor_initializers(body);
        }
        // Restore the process-level context for whatever is lowered next
        // (continuous assignments, processes).
        if let Some(specialization) = specialization {
            self.unbind_record_refs(&specialization.records);
        }
        self.func = None;
        self.cur_fn_ir = None;
        self.depth_arg = "0".to_string();

        let ir_locals = {
            let mut emitted = HashSet::new();
            local_ids
                .into_iter()
                .filter(|local| self.db.variable_lifetime(*local) == VariableLifetime::Static)
                .filter(|local| !static_local_signals.contains_key(local))
                .filter_map(|local| {
                    let (c_name, width, signed, two_state, shortreal) = &locals[&local];
                    emitted.insert(c_name.clone()).then(|| crate::sim::ir::IrLocal {
                        fixed_default: self.fixed_default_literal(local),
                        c_name: c_name.clone(),
                        width: *width,
                        signed: *signed,
                        two_state: *two_state,
                        real: *width == 0,
                        shortreal: *shortreal,
                        string: matches!(self.kind(local), NodeKind::Var { ty } if ty.kind == "string"),
                        initial: None,
                    })
                })
                .collect::<Vec<_>>()
        };
        // Static local signals are persistent observable state. Keep such a
        // function out of private evaluator callbacks even though its
        // storage is no longer represented by `IrFunc.locals`.
        let callback_return_independent = automatic
            || ret.is_none()
            || (static_local_signals.is_empty()
                && !result_written_outside
                && self.static_return_is_callback_independent(body, ft));
        let observed_outputs = shared_outputs
            .iter()
            .map(|(index, _)| {
                formals.get(*index).is_some_and(|(io, _)| {
                    matches!(self.kind(*io), NodeKind::FuncArg { ty, .. } if ty.kind == "string")
                        && self.native_observed(*io, inst)
                })
            })
            .collect::<Vec<_>>();
        let no_entry = format!("function `{}` has no model entry", self.node(ft).name);
        let entry = self.model.funcs.get_mut(meta_ir).ok_or(no_entry)?;
        entry.locals = ir_locals;
        entry.automatic = automatic;
        entry.return_signal = static_return_signal.map(|storage| storage.ir);
        entry.callback_private_formal_copies = callback_private_formal_copies;
        entry.callback_return_independent = callback_return_independent;
        entry.pre_fns = pre_fns;
        entry.body = body_stmts;
        entry.vpi_automatics = vpi_automatics;
        for ((index, name), observed) in shared_outputs.into_iter().zip(observed_outputs) {
            if let Some(formal) = entry.formals.get_mut(index) {
                formal.shared_local = Some(name);
                formal.shared_observed = observed;
            }
        }
        let _ = (guard, decl, has_ret, ret_x, c_name.as_str());
        Ok(())
    }

    /// The automatic variables a VPI frame of `ft` lists (37.39 detail 1),
    /// in the order of industry-standard behaviour: the function-name
    /// return variable, `this` for a non-static method, the formals, then
    /// the automatic locals the body declares at its top level, each in
    /// declaration order; array variables (fixed-size, dynamic, queue and
    /// associative) follow all the others, formals first. The locals of
    /// the body's blocks follow, flagged and named by their block path; the
    /// frame does not list them (decisions A19-D76, A19-D88). Static locals
    /// are no automatics. The catalog capture types them.
    fn vpi_automatics(
        &self,
        ft: NodeId,
        body: NodeId,
        formals: &[(NodeId, bool)],
        locals: &HashMap<NodeId, (String, u32, bool, bool, bool)>,
        chandle_locals: &HashMap<NodeId, String>,
    ) -> Vec<IrVpiAutomatic> {
        let entry = |name: String, node: NodeId, storage: IrVpiAutoStorage| IrVpiAutomatic {
            name,
            line: self.node(node).line,
            node: u32::try_from(node.index()).unwrap_or(u32::MAX),
            storage,
            shape: None,
            typespec: None,
            size: 0,
            array_type: None,
            signed: false,
            element: None,
            block: false,
        };
        let is_array = |node: NodeId| {
            matches!(
                self.db
                    .type_descriptor(node)
                    .map(|descriptor| &descriptor.shape),
                Some(TypeShape::FixedArray { .. } | TypeShape::Container { .. })
            )
        };
        let NodeKind::FuncTask { ret, is_static, .. } = self.kind(ft) else {
            return Vec::new();
        };
        let class = self
            .node(ft)
            .parent
            .filter(|parent| matches!(self.kind(*parent), NodeKind::ClassDef));
        let mut automatics = Vec::new();
        // The return variable is the leading child named like the
        // subprogram; a method's is named like its frame (`C::m`).
        if ret.is_some() {
            let name = &self.node(ft).name;
            if let Some(variable) = self.node(ft).children.iter().copied().find(|child| {
                matches!(self.kind(*child), NodeKind::Var { .. }) && self.node(*child).name == *name
            }) {
                let shown = match class {
                    Some(class) => format!("{}::{name}", self.node(class).name),
                    None => name.clone(),
                };
                let mut automatic = entry(shown, variable, IrVpiAutoStorage::Return);
                automatic.line = self.node(ft).line;
                automatics.push(automatic);
            }
        }
        if let Some(class) = class.filter(|_| !*is_static) {
            let mut automatic = entry("this".to_owned(), class, IrVpiAutoStorage::This);
            automatic.line = self.node(ft).line;
            automatics.push(automatic);
        }
        let mut arrays = Vec::new();
        for (index, (formal, _)) in formals.iter().enumerate() {
            let NodeKind::FuncArg { ty, .. } = self.kind(*formal) else {
                continue;
            };
            let name = self.node(*formal).name.clone();
            if is_array(*formal) {
                // The emitter decides from the formal's passing form
                // whether its storage has a VPI form.
                arrays.push(entry(name, *formal, IrVpiAutoStorage::Formal(index)));
            } else if ty.kind != "event" {
                automatics.push(entry(name, *formal, IrVpiAutoStorage::Formal(index)));
            }
        }
        // A top-level local is the variable of a declaration statement of
        // the body's statement list.
        let declared = self.node(body).children.iter().flat_map(|statement| {
            self.node(*statement)
                .children
                .iter()
                .copied()
                .filter(|child| self.node(*child).parent == Some(*statement))
        });
        // Where a body local's value lives, and whether it is listed with
        // the arrays; `None` for a variable that is no automatic.
        let storage_of = |child: NodeId| -> Option<(IrVpiAutoStorage, bool)> {
            if !matches!(
                self.kind(child),
                NodeKind::Var { .. } | NodeKind::Array { .. }
            ) || self.db.variable_lifetime(child) != VariableLifetime::Automatic
            {
                return None;
            }
            if let Some(container) = self
                .container_globals
                .get(&child)
                .filter(|_| self.is_subroutine_container(child))
            {
                Some((IrVpiAutoStorage::Container(container.ir), true))
            } else if is_array(child) {
                // A fixed-size array is one packed image local, real cells,
                // a keyed container of packed cells (an activation array)
                // or a descriptor-backed value without a VPI form.
                let storage = if let Some(array) = self
                    .array_globals
                    .get(&child)
                    .filter(|array| self.model.arrays[array.ir].real)
                {
                    IrVpiAutoStorage::Array(array.ir)
                } else if let Some(local) = locals.get(&child) {
                    IrVpiAutoStorage::Local(local.0.clone())
                } else if let Some(array) = self
                    .array_globals
                    .get(&child)
                    .filter(|array| self.model.arrays[array.ir].activation)
                {
                    IrVpiAutoStorage::Array(array.ir)
                } else {
                    IrVpiAutoStorage::Unstored
                };
                Some((storage, true))
            } else if let Some(local) = locals
                .get(&child)
                .map(|local| &local.0)
                .or_else(|| chandle_locals.get(&child))
            {
                Some((IrVpiAutoStorage::Local(local.clone()), false))
            } else if matches!(
                self.db
                    .type_descriptor(child)
                    .map(|descriptor| &descriptor.shape),
                Some(TypeShape::Aggregate(_))
            ) {
                // An unpacked structure or union is a record value: its
                // activation value when it has one (its members are served
                // when the capture types it as a record), else listed
                // without a value.
                let storage = match self.native_roots.get(&child) {
                    Some(value) if self.model.native_values[*value].activation => {
                        IrVpiAutoStorage::NativeValue(*value)
                    }
                    _ => IrVpiAutoStorage::Unstored,
                };
                Some((storage, false))
            } else {
                None
            }
        };
        let mut local_arrays = Vec::new();
        for child in declared {
            let Some((storage, listed_with_arrays)) = storage_of(child) else {
                continue;
            };
            let automatic = entry(self.node(child).name.clone(), child, storage);
            if listed_with_arrays {
                local_arrays.push(automatic);
            } else {
                automatics.push(automatic);
            }
        }
        automatics.extend(arrays);
        automatics.extend(local_arrays);
        // The locals of the body's blocks, named by their block path from
        // the frame, in declaration order (decision A19-D88).
        let frame_path = self.vpi_path(ft);
        let mut pending = vec![ft];
        let mut seen = IdSet::new();
        while let Some(node) = pending.pop() {
            if !seen.insert(node) {
                continue;
            }
            if let Some(path) = self.vpi_block_local_path(node, ft, &frame_path) {
                if let Some((storage, _)) = storage_of(node) {
                    let mut automatic = entry(path, node, storage);
                    automatic.block = true;
                    automatics.push(automatic);
                }
            }
            // A fork's blocks run in their own processes, not this frame.
            if matches!(self.kind(node), NodeKind::Stmt(StmtKind::Fork { .. })) {
                continue;
            }
            let first = pending.len();
            pending.extend(
                self.node(node)
                    .children
                    .iter()
                    .copied()
                    .filter(|child| self.node(*child).parent == Some(node)),
            );
            pending[first..].reverse();
        }
        automatics
    }

    /// Whether a target outside the function's own body names the result
    /// `return_variable`: the target of a continuous assignment, or a
    /// hierarchical name that an assignment or a `ref` actual gives it.
    fn static_return_requires_signal(&self, return_variable: NodeId) -> bool {
        self.outside_targets
            .get_or_init(|| self.find_outside_targets())
            .contains(&return_variable)
    }

    fn find_outside_targets(&self) -> HashSet<NodeId> {
        #[cfg(test)]
        tests::OUTSIDE_TARGET_WALKS.with(|walks| walks.set(walks.get() + 1));
        let mut targets = HashSet::new();
        for &node in self.design_nodes().iter() {
            match self.kind(node) {
                NodeKind::ContAssign { .. } => {
                    if let Some(lhs) = self.node(node).children.first() {
                        self.add_named_variables(*lhs, &mut targets);
                    }
                }
                NodeKind::Stmt(StmtKind::Assign { .. }) => {
                    if let Some(lhs) = self.node(node).children.first() {
                        self.add_hierarchical_variables(*lhs, &mut targets);
                    }
                }
                NodeKind::FuncCall {
                    name,
                    is_task,
                    callee,
                    ..
                } => self.add_hierarchical_ref_actuals(node, name, *is_task, *callee, &mut targets),
                _ => {}
            }
        }
        targets
    }

    fn add_hierarchical_ref_actuals(
        &self,
        call: NodeId,
        name: &str,
        is_task: bool,
        callee: Option<NodeId>,
        targets: &mut HashSet<NodeId>,
    ) {
        let Some(caller_inst) = self.owning_inst(call) else {
            return;
        };
        let Ok((callee, _)) = self.resolve_callee_env(caller_inst, name, is_task, callee) else {
            return;
        };
        let arguments = self.call_argument_nodes(call);
        for ((formal, _), actual) in self.func_formals(callee).iter().zip(arguments) {
            if matches!(
                self.kind(*formal),
                NodeKind::FuncArg {
                    direction: DbDirection::Ref,
                    ..
                }
            ) {
                self.add_hierarchical_variables(actual, targets);
            }
        }
    }

    /// Add the variables that hierarchical names below `node` refer to.
    fn add_hierarchical_variables(&self, node: NodeId, targets: &mut HashSet<NodeId>) {
        match self.kind(node) {
            NodeKind::Expr(ExprKind::HierPath { refs, .. }) => {
                self.add_variables(refs.iter().flatten(), targets);
            }
            NodeKind::Expr(ExprKind::Ref {
                target: Some(target),
            }) if self.db.semantic_detail(node) == Some("HierarchicalValue") => {
                self.add_variables([target], targets);
            }
            _ => {}
        }
        for child in &self.node(node).children {
            self.add_hierarchical_variables(*child, targets);
        }
    }

    /// Add the variables that names below `node` refer to.
    fn add_named_variables(&self, node: NodeId, targets: &mut HashSet<NodeId>) {
        match self.kind(node) {
            NodeKind::Expr(ExprKind::Ref {
                target: Some(target),
            }) => {
                self.add_variables([target], targets);
                return;
            }
            NodeKind::Expr(ExprKind::HierPath { refs, .. }) => {
                self.add_variables(refs.iter().flatten(), targets);
            }
            _ => {}
        }
        for child in &self.node(node).children {
            self.add_named_variables(*child, targets);
        }
    }

    fn add_variables<'n>(
        &self,
        named: impl IntoIterator<Item = &'n NodeId>,
        targets: &mut HashSet<NodeId>,
    ) {
        targets.extend(
            named
                .into_iter()
                .filter(|target| matches!(self.kind(**target), NodeKind::Var { .. })),
        );
    }

    /// Collect the local variables declared by a function/task body's begin
    /// blocks (recursively) into `locals`, keyed by the var arena node.
    /// `prefix` names the C locals after their function (`_f<inst>_<ft>_`).
    #[allow(clippy::too_many_arguments)]
    pub(in super::super) fn collect_func_locals(
        &self,
        node: NodeId,
        locals: &mut HashMap<NodeId, (String, u32, bool, bool, bool)>,
        chandle_locals: &mut HashMap<NodeId, String>,
        process_locals: &mut HashMap<NodeId, String>,
        seq: &mut usize,
        prefix: &str,
    ) -> Result<(), String> {
        if let NodeKind::Stmt(StmtKind::For { body, .. }) = self.kind(node) {
            // For-declaration variables have loop-entry lifetime and are
            // collected by `lower_for`; they are not function-entry locals.
            return self.collect_func_locals(
                *body,
                locals,
                chandle_locals,
                process_locals,
                seq,
                prefix,
            );
        }
        if let NodeKind::Stmt(StmtKind::Foreach { body, vars, .. }) = self.kind(node) {
            // Foreach iterator variables have the same loop-entry lifetime;
            // omitted slots carry no declaration and are skipped naturally.
            // A class key iterator needs its handle storage named here.
            for variable in vars.iter().flatten() {
                if matches!(self.kind(*variable), NodeKind::Var { ty } if is_handle_kind(&ty.kind))
                {
                    chandle_locals.entry(*variable).or_insert_with(|| {
                        let cname = format!("{prefix}_l{seq}");
                        *seq += 1;
                        cname
                    });
                }
            }
            return self.collect_func_locals(
                *body,
                locals,
                chandle_locals,
                process_locals,
                seq,
                prefix,
            );
        }
        if self.is_foreach_iterator(node) {
            // Foreach iterators are declared by `lower_foreach` at loop entry,
            // not as function-entry locals.
            return Ok(());
        }
        if let NodeKind::Var { ty } | NodeKind::Array { ty } = self.kind(node) {
            if self.node(node).parent.is_none() {
                // A detached member declaration reached through a pattern
                // key or a select names a record member, not a local.
                return Ok(());
            }
            if self.is_native_declaration(node) || self.record_declaration(node) {
                // Native record locals are descriptor-backed values declared
                // by `NativeValueDeclare` (see `native_values`); column-layout
                // record locals are declared column by column.
                return Ok(());
            }
            if self.is_subroutine_container(node) {
                // Container locals are declared by `IrContainerStmt::Declare`
                // or persist as static containers (`subroutine_containers`).
                return Ok(());
            }
            if self.array_globals.get(&node).is_some_and(|array| {
                self.model.arrays[array.ir].sparse() || self.model.arrays[array.ir].real
            }) {
                return Ok(());
            }
            self.explicit_local_lifetime(node)?;
            // An automatic process handle is a counted local; a static one
            // is plain handle storage holding pinned identities.
            if ty.kind == "class"
                && ty.type_name.as_deref() == Some("process")
                && self.db.variable_lifetime(node) == VariableLifetime::Automatic
            {
                process_locals.entry(node).or_insert_with(|| {
                    let cname = format!("{prefix}_p{seq}");
                    *seq += 1;
                    cname
                });
                return Ok(());
            }
            if is_handle_kind(&ty.kind) {
                chandle_locals.entry(node).or_insert_with(|| {
                    let cname = format!("{prefix}_l{seq}");
                    *seq += 1;
                    cname
                });
                return Ok(());
            }
            if locals.contains_key(&node) {
                return Ok(());
            }
            let (w, shortreal) = if ty.kind == "string" {
                (0, false)
            } else if is_real_kind(&ty.kind) {
                (0, ty.kind == "shortreal")
            } else {
                (
                    match self.fixed_value_width(node).or(ty.width) {
                        Some(w) if w <= LLG_MAX_WIDTH => w,
                        Some(w) => {
                            return Err(format!(
                                "local `{}` is {w} bits wide; the runtime supports at most \
                         {LLG_MAX_WIDTH}",
                                self.node(node).name
                            ))
                        }
                        None => {
                            return Err(match self.unrepresented_storage_reason(node) {
                                Some(reason) => {
                                    format!("local `{}`: {reason}", self.node(node).name)
                                }
                                None => format!("local `{}` has no width", self.node(node).name),
                            })
                        }
                    },
                    false,
                )
            };
            let cname = format!("{prefix}_l{seq}");
            *seq += 1;
            locals.insert(
                node,
                (
                    cname,
                    w,
                    if w == 0 {
                        false
                    } else {
                        self.query_descriptor(node)
                            .map_or(ty.signed, |descriptor| descriptor.info.signed)
                    },
                    if w == 0 {
                        false
                    } else {
                        self.db.is_two_state_type(node) || is_two_state_kind(&ty.kind)
                    },
                    shortreal,
                ),
            );
            return Ok(());
        }
        for c in &self.node(node).children {
            self.collect_func_locals(*c, locals, chandle_locals, process_locals, seq, prefix)?;
        }
        Ok(())
    }

    fn explicit_local_lifetime(&self, node: NodeId) -> Result<Option<&'static str>, String> {
        use crate::core::db::VariableLifetimeQualifier;
        match self.db.variable_lifetime_qualifier(node) {
            VariableLifetimeQualifier::None => Ok(None),
            VariableLifetimeQualifier::Static => Ok(Some("static")),
            VariableLifetimeQualifier::Automatic => Ok(Some("automatic")),
            VariableLifetimeQualifier::Ambiguous => Err(format!(
                "subprogram local `{}` has ambiguous explicit lifetime provenance",
                self.node(node).name
            )),
            VariableLifetimeQualifier::Unavailable => Err(format!(
                "cannot determine whether subprogram local `{}` has an explicit lifetime qualifier because admitted source provenance is unavailable",
                self.node(node).name
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::compile::{compile_sources_checked, CompileOpts, OwnedSource};

    thread_local! {
        pub(super) static OUTSIDE_TARGET_WALKS: std::cell::Cell<usize> =
            const { std::cell::Cell::new(0) };
    }

    /// The written results by function name, and the walks of the design
    /// that found them.
    fn results_written_outside(source: &str) -> (Vec<(String, bool)>, usize) {
        let output = compile_sources_checked(
            &[OwnedSource::compilation_unit("results.sv", source)],
            &CompileOpts {
                top: Some("tb".to_owned()),
                ..Default::default()
            },
        )
        .unwrap();
        let db = Db::from_slang(&output.snapshot).unwrap();
        let semantic = crate::sim::semantic::SemanticModel::from_db(&db);
        let cg = Codegen::new(&semantic);
        OUTSIDE_TARGET_WALKS.with(|walks| walks.set(0));
        let mut results = Vec::new();
        for &node in cg.design_nodes().iter() {
            if !matches!(cg.kind(node), NodeKind::FuncTask { .. }) {
                continue;
            }
            let variable = cg
                .node(node)
                .children
                .iter()
                .copied()
                .find(|child| matches!(cg.kind(*child), NodeKind::Var { .. }));
            if let Some(variable) = variable {
                results.push((
                    cg.node(node).name.clone(),
                    cg.static_return_requires_signal(variable),
                ));
            }
        }
        (results, OUTSIDE_TARGET_WALKS.with(std::cell::Cell::get))
    }

    #[test]
    fn results_named_by_outside_targets_are_found() {
        let (results, _) = results_written_outside(
            "module tb; \
             function int plain(input int x); plain = x; endfunction \
             function int named(input int x); named = x; endfunction \
             function int actual(input int x); actual = x; endfunction \
             function int read(input int x); read = x; endfunction \
             task automatic set(ref int r); r = 3; endtask \
             int v; \
             initial begin tb.named.named = 2; set(tb.actual.actual); v = tb.read.read; \
             v = plain(1) + named(1) + actual(1) + read(1); end endmodule",
        );
        let written = results
            .iter()
            .filter(|(_, written)| *written)
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(written, ["named", "actual"], "{results:?}");
    }

    /// Every static function once walked the whole design.
    #[test]
    fn the_design_is_walked_once_for_all_static_functions() {
        let (results, walks) = results_written_outside(
            "module m(output int o); function int f(input int x); f = x; endfunction \
             assign o = f(1); endmodule \
             module tb; int o[20]; \
             for (genvar g = 0; g < 20; g++) begin : gen m u(o[g]); end endmodule",
        );
        assert_eq!(results.len(), 20);
        assert_eq!(walks, 1);
    }
}
