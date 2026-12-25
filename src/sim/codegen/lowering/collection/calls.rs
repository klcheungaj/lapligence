//! Calls.

use super::*;

/// Statements around a value call for the record actuals that are no record
/// storage and the element actuals of output formals.
#[derive(Default)]
pub(in crate::sim::codegen) struct CallElementCopies {
    pub(in super::super) before: Vec<IrStmt>,
    pub(in super::super) after: Vec<IrStmt>,
}

impl<'a> Codegen<'a> {
    /// The caller-side temporary of a packed output or inout formal bound in
    /// an expression call `call` (copy-out at the return, decision S13-D1),
    /// with the read of the formal's storage that later defaults observe.
    /// An actual naming a whole packed or real element of a queue, dynamic or
    /// associative array copies out into a caller local that a statement of
    /// `copies.after` stores into the element, located there again (SV
    /// 13.5.2, decision EO-D3).
    #[allow(clippy::too_many_arguments)]
    pub(in super::super) fn packed_output_temp(
        &mut self,
        scope_path: &str,
        call: NodeId,
        idx: usize,
        io: NodeId,
        callee_inst: NodeId,
        bound_arg: &BoundArg,
        copies: &mut CallElementCopies,
    ) -> Result<(IrCallArg, IrExpr), String> {
        let tname = format!("_t{}_{}", call.0, idx);
        let read_actual = matches!(
            self.kind(io),
            NodeKind::FuncArg {
                direction: DbDirection::Inout,
                ..
            }
        );
        let mode = super::super::containers::StreamTargetMode::CopyOut;
        if self
            .stream_mixed_targets(scope_path, bound_arg.expr, mode, Operation::Assignment)?
            .is_some()
        {
            // An expression call has no statement after it to run the
            // checked unpack in; statement calls support it.
            return Err(format!(
                "streaming `with` copy-out target whose range is runtime-valued or outside the array bounds is not supported for a function call inside an expression in `{scope_path}`"
            ));
        }
        let tag = format!("{}_{idx}", call.0);
        let element = self.container_element_path(bound_arg.expr).is_some()
            || self.associative_string_element(bound_arg.expr).is_some()
            || self.copied_out_nested_element(bound_arg.expr);
        let element_writeback = if element {
            self.container_element_writeback(
                scope_path,
                bound_arg.expr,
                &tag,
                read_actual,
                TargetSelectors::AtCopyOut,
            )?
        } else {
            None
        };
        let (wb, actual_read, selector_inits) = match element_writeback {
            Some((mut writeback, read)) => {
                let local = format!("_sco{tag}");
                let (width, signed) = (bound_arg.width, bound_arg.signed);
                copies.before.extend(writeback.take_prelude());
                copies.before.push(IrStmt::DeclLocal {
                    name: local.clone(),
                    width,
                    signed,
                    two_state: bound_arg.two_state,
                    init: super::super::statements::default_real_local_initializer(width),
                });
                copies.after.push(writeback.store(
                    &self.model,
                    IrExpr::new(IrExprKind::LocalRead(local.clone()), width, signed, None),
                )?);
                let lhs = IrLhs::WholeRef {
                    addr: format!("&{local}"),
                    width,
                    signed,
                    two_state: bound_arg.two_state,
                    shortreal: false,
                };
                (lhs, read, Vec::new())
            }
            // The element store needs a statement after the call.
            None if element => {
                return Err(format!(
                    "output or inout actual naming a queue, dynamic or associative array element is supported only when the call is a statement in `{scope_path}`"
                ));
            }
            None => self.lower_call_actual(
                scope_path,
                bound_arg.expr,
                &tag,
                read_actual,
                TargetSelectors::AtCopyOut,
            )?,
        };
        let init_ir = self.lower_call_temp_init_from_expr(io, bound_arg, actual_read)?;
        let storage = self.static_formals.get(&(callee_inst, io)).cloned();
        let (storage_addr, storage_lhs, storage_read) = if let Some(storage) = storage {
            let lhs = IrLhs::Whole(storage.ir);
            let read = sig_read_expr_full(&storage);
            (
                Some(format!("&{}", storage.global)),
                Some(Box::new(lhs)),
                Some(Box::new(read)),
            )
        } else {
            (None, None, None)
        };
        // Later defaults observe the actual formal storage. Static
        // outputs retain their old value; only inouts copy in. An
        // automatic output instead starts with its typed local default.
        let formal_read = storage_read.as_deref().cloned().unwrap_or_else(|| {
            IrExpr::new(
                IrExprKind::LocalRead(tname.clone()),
                bound_arg.width,
                bound_arg.signed,
                None,
            )
        });
        Ok((
            IrCallArg::OutTemp {
                name: tname,
                init: init_ir.map(Box::new),
                writeback: Box::new(wb),
                storage_addr,
                storage_lhs,
                storage_read,
                selector_inits,
            },
            formal_read,
        ))
    }

    /// The design node of source call `call` as the `vpiOrigin` of the
    /// frame it activates (37.39); `None` in a continuous assignment, whose
    /// evaluation runs in no thread (decision A19-D75).
    pub(in super::super) fn vpi_call_origin(&self, call: NodeId) -> Option<u32> {
        if self.continuous_lowering {
            return None;
        }
        u32::try_from(call.index()).ok()
    }

    pub(in super::super) fn ref_lhs_type(&self, lhs: &IrLhs) -> Option<(u32, bool, bool, bool)> {
        match lhs {
            IrLhs::PackedSelect {
                target,
                steps,
                signed,
                two_state,
            } => Some((
                steps.last()?.width,
                *signed,
                *two_state || self.ref_lhs_type(target)?.2,
                self.ref_lhs_type(target)?.3,
            )),
            IrLhs::TaggedSelect {
                target,
                steps,
                signed,
                two_state,
                ..
            } => Some((
                steps.last()?.selection.width,
                *signed,
                *two_state || self.ref_lhs_type(target)?.2,
                self.ref_lhs_type(target)?.3,
            )),
            IrLhs::Whole(index) => match self.model.signal(*index).ty {
                IrType::Packed {
                    width,
                    signed,
                    two_state,
                } => Some((width, signed, two_state, false)),
                IrType::Real { .. } => None,
            },
            IrLhs::WholeRef {
                width,
                signed,
                two_state,
                ..
            } => Some((*width, *signed, *two_state, false)),
            IrLhs::Ref {
                width,
                signed,
                two_state,
                const_ref,
                ..
            } => Some((*width, *signed, *two_state, *const_ref)),
            IrLhs::Bit(_, _, two_state) => Some((1, false, *two_state, false)),
            IrLhs::Part(_, left, right, two_state) => {
                Some((left.abs_diff(*right) as u32 + 1, false, *two_state, false))
            }
            IrLhs::IdxPart(_, _, _, width, _, two_state) => {
                Some((*width, false, *two_state, false))
            }
            IrLhs::ArrayElem { arr, elem_sel, .. } => {
                let array = self.model.arrays.get(*arr)?;
                let (width, signed) = match elem_sel {
                    IrElemSel::Whole => (array.elem_width, array.signed),
                    IrElemSel::Part(left, right) => (left.abs_diff(*right) as u32 + 1, false),
                    IrElemSel::Bit(_) => (1, false),
                    IrElemSel::Indexed { width, .. } => (*width, false),
                    IrElemSel::PackedChain(steps) => {
                        (steps.last().map_or(0, |step| step.width), false)
                    }
                };
                Some((width, signed, array.two_state, false))
            }
            IrLhs::Stream { .. } => None,
        }
    }

    /// Lower a `func_call` expression used as a value: `fn_<callee>(<args>,
    /// <depth>)` with output/inout formals bound to caller-side temps that
    /// are written back into the bound actuals after the call (the backend
    /// wraps those into one GNU statement expression).
    pub(in super::super) fn lower_func_call_expr(
        &mut self,
        scope_path: &str,
        h: NodeId,
        name: &str,
        callee: Option<NodeId>,
    ) -> Result<IrExpr, String> {
        let args = self.call_argument_nodes(h);
        self.lower_func_call_expr_with_args(scope_path, h, name, callee, &args)
    }

    /// Lower a resolved function call with an explicit argument list.  The
    /// class constructor path uses this for Slang's implicit base
    /// `super.new()` call, whose source has no call-expression node of its
    /// own but still needs the callee's default argument binding.
    pub(in super::super) fn lower_func_call_expr_with_args(
        &mut self,
        scope_path: &str,
        h: NodeId,
        name: &str,
        callee: Option<NodeId>,
        args: &[NodeId],
    ) -> Result<IrExpr, String> {
        // Only the outermost call may be a container-result call whose
        // storage the caller appends; nested argument calls may not.
        let container_result_call = std::mem::take(&mut self.container_result_call);
        let mut virtual_call_info = self.virtual_interface_method_info(h)?;
        let (ft, callee_inst) = if let Some((_, _, ft, callee_inst, _)) = virtual_call_info {
            (ft, callee_inst)
        } else {
            self.resolve_callee_env(self.inst, name, false, callee)?
        };
        let meta = self
            .func_meta
            .get(&ft)
            .cloned()
            .ok_or_else(|| format!("function `{name}` has no C name"))?;
        if meta.is_task {
            return Err(format!(
                "task call `{name}` used as an expression in `{scope_path}`"
            ));
        }
        if self.container_return(ft) && !container_result_call {
            return Err(format!(
                "container result of `{name}` in `{scope_path}` must be assigned whole to a container variable"
            ));
        }
        if self.record_return(ft) && !std::mem::take(&mut self.record_call_result) {
            // Outside a record context the result is its packed image.
            let mut statements = Vec::new();
            let value = self.record_call_result_value(scope_path, ft, h, &mut statements)?;
            let image = self.record_image(scope_path, &value)?;
            return Ok(Self::record_sequence(statements, image));
        }
        let formals = meta.formals.clone();
        let bound = self.bind_call_args(self.inst, &formals, args)?;
        let dispatch = self.record_ref_dispatch(h, virtual_call_info.is_some());
        let records = self.record_ref_bindings(&formals, &bound);
        let function = match virtual_call_info.as_mut().filter(|_| !records.is_empty()) {
            Some((interface, method, ..)) => {
                let (bound_method, function) =
                    // A function cannot wait, so no formal is watched.
                    self.record_ref_interface_method(
                        *interface,
                        *method,
                        ft,
                        &records,
                        Vec::new(),
                    )?;
                *method = bound_method;
                function
            }
            None => self.record_ref_callee(ft, callee_inst, &formals, &bound, meta.ir, dispatch)?,
        };
        // `ret` is `None` for void functions; when the frontend accepts one as
        // a value (for example `out <= vf(4'd2);`), emit the call for its
        // side effects and yields all-X.
        let ret_val = meta.ret;
        let (ret_w, ret_s, _, _) = ret_val.unwrap_or((1, false, false, false));
        let mut copies = CallElementCopies::default();
        let out_args = self.lower_call_arguments(
            scope_path,
            h,
            name,
            callee_inst,
            &formals,
            &bound,
            &mut copies,
            false,
        )?;
        // A class method written without an explicit receiver inside another
        // class method is represented as a plain function call by Slang. Bind
        // that call to the current `this` (or the object under construction).
        let (receiver, virtual_call) =
            if let Some((descriptor, method, _, _, receiver)) = virtual_call_info {
                (
                    None,
                    Some(crate::sim::ir::IrVirtualCall {
                        interface: descriptor,
                        method,
                        receiver: self.lower_virtual_interface_receiver(scope_path, h, receiver)?,
                        site: self.required_site("virtual interface method call", scope_path, h),
                    }),
                )
            } else if self.model.funcs[meta.ir].receiver_class.is_some()
                && matches!(self.kind(h), NodeKind::FuncCall { .. })
            {
                // A constraint function of the randomized object (18.5.11).
                let owner = self
                    .class_method_owner(ft)
                    .and_then(|class| self.class_nodes.get(&class).copied());
                (
                    self.rand_receiver_for(owner)
                        .or_else(|| self.class_init_receiver.clone())
                        .or_else(|| self.method_receiver()),
                    None,
                )
            } else {
                (None, None)
            };
        let is_class_constructor =
            self.class_method_owner(ft).is_some() && self.node(ft).name == "new";
        if ret_val.is_none()
            && !self.nonflatten_function(ft)
            && !self.record_return(ft)
            && !self.native_return(ft)
            && !self.container_return(ft)
            && !self.real_array_return(ft)
            && !is_class_constructor
            && !self.lowering_assertion_match_item
        {
            self.warn_at(
                h,
                format!("void function `{name}` used as a value in `{scope_path}`; result is X"),
            );
        }
        let depth = parse_depth(&self.depth_arg);
        let call = IrExpr::new(
            IrExprKind::CallFn(Box::new(IrCallExpr {
                f: function,
                args: out_args,
                depth,
                receiver,
                virtual_dispatch: false,
                virtual_call,
                void_x: ret_val.is_none(),
                dpi_site: self.dpi_call_site(function, h),
                vpi_call: self.vpi_call_origin(h),
            })),
            ret_w,
            ret_s,
            None,
        );
        self.record_call_operand(scope_path, copies.before, call, copies.after)
    }

    /// Lower the actuals of a function call used as a value, in the C
    /// parameter order: address arguments, then inputs. `copies` receives
    /// the statements the caller runs around the call: those staging record
    /// actuals that are no record storage, those of a packed, real or string
    /// element bound to an output formal and, with `element_copies`, those
    /// of a handle element. Without `element_copies` a handle element has no
    /// storage to pass.
    #[allow(clippy::too_many_arguments)]
    pub(in super::super) fn lower_call_arguments(
        &mut self,
        scope_path: &str,
        h: NodeId,
        name: &str,
        callee_inst: NodeId,
        formals: &[(NodeId, bool)],
        bound: &[BoundArg],
        copies: &mut CallElementCopies,
        element_copies: bool,
    ) -> Result<Vec<IrCallArg>, String> {
        self.lower_call_arguments_unlocated(
            scope_path,
            h,
            name,
            callee_inst,
            formals,
            bound,
            copies,
            element_copies,
        )
        .map_err(|error| self.locate_error(h, error))
    }

    /// [`Self::lower_call_arguments`] before its failure is located.
    #[allow(clippy::too_many_arguments)]
    fn lower_call_arguments_unlocated(
        &mut self,
        scope_path: &str,
        h: NodeId,
        name: &str,
        callee_inst: NodeId,
        formals: &[(NodeId, bool)],
        bound: &[BoundArg],
        copies: &mut CallElementCopies,
        element_copies: bool,
    ) -> Result<Vec<IrCallArg>, String> {
        let mut out_args: Vec<IrCallArg> = Vec::new();
        // Inputs are gathered by two passes below; the formal index keeps
        // them in the callee's declaration order (the C parameter order).
        let mut in_args: Vec<(usize, IrCallArg)> = Vec::new();
        let mut arg_irs: Vec<Option<IrExpr>> = vec![None; formals.len()];
        // Columns after the first of column-layout record formals, in the
        // order their trailing IR formals were declared.
        let mut record_out_args = Vec::new();
        let mut record_in_args = Vec::new();
        // Open-array formals bound below to storage of the actual's type.
        let mut open_storage = vec![false; formals.len()];
        // Inputs evaluated before the copy-ins and bindings after them
        // (decision EO-D3).
        let until = self.early_actuals_until(formals, bound);
        let mut early: Vec<Option<IrCallArg>> = (0..formals.len()).map(|_| None).collect();
        for (idx, (io, is_out)) in formals.iter().enumerate() {
            if let Some((statement, actual)) = self.early_input_actual(
                scope_path,
                formals,
                bound,
                idx,
                until,
                &mut arg_irs,
                format!("_llg_ea{}_{idx}", h.0),
            )? {
                copies.before.push(statement);
                early[idx] = Some(actual.argument());
                continue;
            }
            if bound[idx].is_event {
                let (address, argument) =
                    self.event_call_argument(scope_path, name, *io, *is_out, bound[idx].expr)?;
                if address {
                    out_args.push(argument);
                } else {
                    in_args.push((idx, argument));
                }
                continue;
            }
            // See `lower_call_stmts`: storage of the actual's own type.
            if let Some(argument) = self.dpi_open_storage_argument(*io, bound[idx].expr)? {
                open_storage[idx] = true;
                if *is_out {
                    out_args.push(argument);
                } else {
                    in_args.push((idx, argument));
                }
                continue;
            }
            if self.is_subroutine_container(*io) {
                // A member of a record element read after an effect is bound
                // after the actuals before it (decisions EO-D3, EO-D4).
                if let Some(bindings) = self.take_placed_interface_bindings(bound[idx].expr) {
                    copies.before.extend(bindings);
                }
                let argument =
                    self.container_call_argument(scope_path, *io, bound[idx].expr, None, None)?;
                // `ref` formals pass by address with the outputs.
                if *is_out || self.is_ref_formal(*io) {
                    out_args.push(argument);
                } else {
                    in_args.push((idx, argument));
                }
                continue;
            }
            if self.record_declaration(*io) {
                let address = *is_out
                    || matches!(
                        self.kind(*io),
                        NodeKind::FuncArg {
                            direction: DbDirection::Ref,
                            ..
                        }
                    );
                let mut prelude = self.native_call_prelude.take();
                let columns = self.record_call_columns(
                    scope_path,
                    *io,
                    bound[idx].expr,
                    Some(match prelude.as_mut() {
                        Some((before, after)) => (before, after),
                        None => (&mut copies.before, &mut copies.after),
                    }),
                );
                self.native_call_prelude = prelude;
                let mut columns = columns?.into_iter();
                let first = columns
                    .next()
                    .ok_or("column-layout record formal has no columns")?;
                if address {
                    out_args.push(first);
                    record_out_args.extend(columns);
                } else {
                    in_args.push((idx, first));
                    record_in_args.extend(columns);
                }
                continue;
            }
            if self.is_native_declaration(*io) {
                let argument = self.native_expression_argument(scope_path, *io, bound[idx].expr)?;
                if *is_out || self.is_ref_formal(*io) {
                    out_args.push(argument);
                } else {
                    in_args.push((idx, argument));
                }
                continue;
            }
            if self.real_formal_array(*io).is_some() {
                let argument = self.real_array_argument(scope_path, *io, bound[idx].expr)?;
                if *is_out
                    || matches!(
                        self.kind(*io),
                        NodeKind::FuncArg {
                            direction: DbDirection::Ref,
                            ..
                        }
                    )
                {
                    out_args.push(argument);
                } else {
                    in_args.push((idx, argument));
                }
                continue;
            }
            if self.fixed_formal_array(*io).is_some() {
                let argument = IrCallArg::FixedValue(Box::new(
                    self.lower_fixed_value(scope_path, bound[idx].expr)?,
                ));
                if *is_out
                    || matches!(
                        self.kind(*io),
                        NodeKind::FuncArg {
                            direction: DbDirection::Ref,
                            ..
                        }
                    )
                {
                    out_args.push(argument);
                } else {
                    in_args.push((idx, argument));
                }
                continue;
            }

            if matches!(
                self.kind(*io),
                NodeKind::FuncArg { ty, .. } if is_handle_kind(&ty.kind)
            ) {
                let is_ref = matches!(
                    self.kind(*io),
                    NodeKind::FuncArg {
                        direction: DbDirection::Ref,
                        ..
                    }
                );
                if is_ref || *is_out {
                    if is_ref {
                        if let Some(argument) =
                            self.handle_element_ref(scope_path, bound[idx].expr)?
                        {
                            out_args.push(argument);
                            continue;
                        }
                    }
                    if self.is_process_formal(*io) {
                        if let Some(argument) = self.process_formal_expression_binding(
                            scope_path,
                            *io,
                            bound[idx].expr,
                            is_ref,
                        )? {
                            out_args.push(argument);
                            continue;
                        }
                    }
                    if element_copies && !is_ref {
                        let copy_in = matches!(
                            self.kind(*io),
                            NodeKind::FuncArg {
                                direction: DbDirection::Inout,
                                ..
                            }
                        );
                        if let Some((prelude, address, store)) = self.handle_element_copy_out(
                            scope_path,
                            bound[idx].expr,
                            copy_in,
                            &format!("_hout_{}_{idx}", h.0),
                        )? {
                            copies.before.extend(prelude);
                            copies.after.push(store);
                            out_args.push(IrCallArg::ChandleAddr(address));
                            continue;
                        }
                    }
                    let (target, _) = self.lower_chandle_lvalue(scope_path, bound[idx].expr)?;
                    let address = self.chandle_target_address(&target);
                    if is_ref {
                        out_args.push(IrCallArg::ChandleRefAddr(address));
                    } else {
                        out_args.push(IrCallArg::ChandleAddr(address));
                    }
                }
                continue;
            }
            let is_ref = matches!(
                self.kind(*io),
                NodeKind::FuncArg {
                    direction: DbDirection::Ref,
                    ..
                }
            );
            if is_ref {
                let (const_ref, ref_static) = match self.kind(*io) {
                    NodeKind::FuncArg {
                        direction: DbDirection::Ref,
                        const_ref,
                        ref_static,
                        ..
                    } => (*const_ref, *ref_static),
                    _ => unreachable!("ref formal"),
                };
                if bound[idx].string {
                    if let Some(argument) =
                        self.string_element_ref(scope_path, bound[idx].expr, const_ref)?
                    {
                        out_args.push(argument);
                        continue;
                    }
                    if !const_ref {
                        self.ensure_string_actual_writable(scope_path, bound[idx].expr)?;
                    }
                    // Functions cannot wait on their formals.
                    out_args.push(IrCallArg::StringRefAddr {
                        addr: self.lower_string_actual_address(scope_path, bound[idx].expr)?,
                        const_ref,
                        observed: false,
                    });
                } else {
                    out_args.push(self.lower_ref_arg(
                        scope_path,
                        &bound[idx],
                        const_ref,
                        ref_static,
                    )?);
                }
                if !bound[idx].string && !matches!(out_args.last(), Some(IrCallArg::ElementRef(_)))
                {
                    let read_ir = self.lower_expr(scope_path, bound[idx].expr)?;
                    arg_irs[idx] = Some(read_ir);
                }
                continue;
            }
            if *is_out {
                if bound[idx].string {
                    let copy_in = matches!(
                        self.kind(*io),
                        NodeKind::FuncArg {
                            direction: DbDirection::Inout,
                            ..
                        }
                    );
                    // A string element of a container copies out like a
                    // packed one (decision EO-D3).
                    if let Some((prelude, address, store)) = self.string_element_copy_out(
                        scope_path,
                        bound[idx].expr,
                        copy_in,
                        &format!("_stout_{}_{idx}", h.0),
                    )? {
                        copies.before.extend(prelude);
                        copies.after.push(store);
                        out_args.push(IrCallArg::StringOutAddr(address));
                        continue;
                    }
                    self.ensure_string_actual_writable(scope_path, bound[idx].expr)?;
                    let tname = format!("_st{}_{}", h.0, idx);
                    let writeback =
                        self.lower_string_actual_address(scope_path, bound[idx].expr)?;
                    let init = copy_in
                        .then(|| self.lower_string(scope_path, bound[idx].expr))
                        .transpose()?;
                    let (storage_addr, storage_read) = self
                        .static_string_formals
                        .get(&(callee_inst, *io))
                        .map(|object| {
                            (
                                Some(format!("&{}", self.model.objects[*object].c_name)),
                                Some(Box::new(IrStringExpr::Read(*object))),
                            )
                        })
                        .unwrap_or((None, None));
                    out_args.push(IrCallArg::StringOutTemp {
                        name: tname,
                        init: init.map(Box::new),
                        writeback,
                        storage_addr,
                        storage_read,
                    });
                    continue;
                }
                let (mut argument, formal_read) = self.packed_output_temp(
                    scope_path,
                    h,
                    idx,
                    *io,
                    callee_inst,
                    &bound[idx],
                    copies,
                )?;
                // Copied in at its place among the actuals (decision EO-D3).
                if let (true, IrCallArg::OutTemp { init, .. }) =
                    (until.is_some_and(|until| idx < until), &mut argument)
                {
                    if let Some(value) = init.take() {
                        *init = Some(Box::new(Self::early_copy_in(
                            *value,
                            format!("_llg_ec{}_{idx}", h.0),
                            &mut copies.before,
                        )));
                    }
                }
                arg_irs[idx] = Some(formal_read);
                out_args.push(argument);
            }
        }
        for (idx, (io, is_out)) in formals.iter().enumerate() {
            if let Some(argument) = early[idx].take() {
                in_args.push((idx, argument));
                continue;
            }
            if bound[idx].is_event
                || open_storage[idx]
                || self.fixed_formal_array(*io).is_some()
                || self.is_native_declaration(*io)
                || self.is_subroutine_container(*io)
                || self.real_formal_array(*io).is_some()
            {
                continue;
            }
            let is_ref = matches!(
                self.kind(*io),
                NodeKind::FuncArg {
                    direction: DbDirection::Ref,
                    ..
                }
            );
            if !*is_out
                && !is_ref
                && matches!(self.kind(*io), NodeKind::FuncArg { ty, .. } if is_handle_kind(&ty.kind))
            {
                in_args.push((
                    idx,
                    IrCallArg::ChandleVal(self.lower_handle_argument(
                        scope_path,
                        *io,
                        bound[idx].expr,
                    )?),
                ));
            } else if !*is_out && !is_ref {
                if bound[idx].string {
                    in_args.push((
                        idx,
                        IrCallArg::StringVal(self.lower_string(scope_path, bound[idx].expr)?),
                    ));
                    continue;
                }
                let ir = self.lower_bound_arg(scope_path, formals, bound, idx, &mut arg_irs)?;
                arg_irs[idx] = Some(IrExpr::new(
                    IrExprKind::LocalRead(crate::sim::ir::call_argument_name(idx)),
                    ir.width,
                    ir.signed,
                    None,
                ));
                in_args.push((idx, IrCallArg::Val(ir)));
            }
        }
        in_args.sort_by_key(|(idx, _)| *idx);
        out_args.extend(record_out_args);
        out_args.extend(in_args.into_iter().map(|(_, argument)| argument));
        out_args.extend(record_in_args);
        Ok(out_args)
    }
}
