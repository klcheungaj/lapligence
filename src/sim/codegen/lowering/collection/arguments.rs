//! Arguments.

use super::*;
use crate::sim::ir::IrElementRefKind;

impl<'a> Codegen<'a> {
    /// A call argument a frontend can synthesize for a *missing named* argument: a
    /// location-less `0` constant (genuine `0` literals carry a source line).
    fn is_synthetic_arg(&self, a: NodeId) -> bool {
        if self.node(a).line != 0 {
            return false;
        }
        match self.kind(a) {
            NodeKind::Expr(ExprKind::Constant { value, .. }) => matches!(
                value,
                ValueData::Int(0)
                    | ValueData::UInt(0)
                    | ValueData::Scalar(crate::core::value::ScalarValue::Zero)
            ),
            _ => false,
        }
    }

    /// Bind a call's positional arguments to the callee's formals, in formal
    /// order. Missing (or frontend-synthesized) arguments fall back to the
    /// formal's default expression; a formal without a default errors.
    pub(in super::super) fn bind_call_args(
        &self,
        _inst: NodeId,
        formals: &[(NodeId, bool)],
        args: &[NodeId],
    ) -> Result<Vec<BoundArg>, String> {
        let mut bound = Vec::with_capacity(formals.len());
        for (idx, (io, is_out)) in formals.iter().enumerate() {
            let (w, s, two_state, real, shortreal, is_event, is_string) = match self.kind(*io) {
                NodeKind::FuncArg { ty, .. } => {
                    // An open-array formal's payload follows the actual;
                    // see below once the actual is known.
                    if self.db.dpi_open_type(*io).is_some()
                        || self.fixed_formal_array(*io).is_some()
                        || self.is_native_declaration(*io)
                        || self.is_subroutine_container(*io)
                        || self.real_formal_array(*io).is_some()
                    {
                        (0, false, false, false, false, false, false)
                    } else if ty.kind == "event" {
                        (0, false, false, false, false, true, false)
                    } else if is_handle_kind(&ty.kind) {
                        (0, false, false, false, false, false, false)
                    } else if ty.kind == "string" {
                        (0, false, false, false, false, false, true)
                    } else {
                        if is_real_kind(&ty.kind) {
                            (0, false, false, true, ty.kind == "shortreal", false, false)
                        } else if let Some(w) = self.formal_value_width(*io) {
                            (
                                w,
                                ty.signed,
                                self.db.is_two_state_type(*io) || is_two_state_kind(&ty.kind),
                                false,
                                false,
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
                                    false,
                                    false,
                                ),
                                Some(w) => {
                                    return Err(format!(
                                        "formal `{}` is {w} bits wide; the runtime supports \
                             at most {LLG_MAX_WIDTH}",
                                        self.node(*io).name
                                    ))
                                }
                                None => {
                                    return Err(format!(
                                        "formal `{}` has no width",
                                        self.node(*io).name
                                    ))
                                }
                            }
                        }
                    }
                }
                _ => unreachable!("non-FuncArg in formals"),
            };
            let default = match self.kind(*io) {
                NodeKind::FuncArg { default, .. } => *default,
                _ => unreachable!(),
            };
            let (mut expr, is_default) = match args.get(idx) {
                // Slang inserts the formal's owned default expression node
                // directly into the elaborated call argument list.
                Some(a) if Some(*a) == default => (*a, true),
                Some(a) if !self.is_synthetic_arg(*a) => (*a, false),
                _ => (
                    default.ok_or_else(|| {
                        format!(
                            "missing argument for formal `{}` of `{}`",
                            self.node(*io).name,
                            self.node(*io)
                                .parent
                                .map(|p| self.node(p).name.clone())
                                .unwrap_or_default()
                        )
                    })?,
                    true,
                ),
            };
            if *is_out && !is_default {
                if let NodeKind::Expr(ExprKind::Operation { op, operands, .. }) = self.kind(expr) {
                    if *op == Operation::Assignment {
                        let [actual, _converted] = operands.as_slice() else {
                            return Err(format!(
                                "output argument for formal `{}` has a malformed assignment wrapper",
                                self.node(*io).name
                            ));
                        };
                        expr = *actual;
                    }
                }
            }
            let (w, two_state) = match self.db.dpi_open_type(*io) {
                Some(open) => self.dpi_open_payload(*io, open, expr)?,
                None => (w, two_state),
            };
            bound.push(BoundArg {
                width: w,
                signed: s,
                two_state,
                real,
                shortreal,
                string: is_string,
                expr,
                is_default,
                is_event,
            });
        }
        Ok(bound)
    }

    /// Return source arguments in formal order. Slang keeps a method receiver
    /// as the first structural child, while ordinary function calls contain
    /// only their argument expressions.
    pub(in super::super) fn call_argument_nodes(&self, call: NodeId) -> Vec<NodeId> {
        let children = self.node(call).children.as_slice();
        match self.kind(call) {
            NodeKind::MethodCall {
                receiver: Some(receiver),
                ..
            } if children.first() == Some(receiver) => children[1..].to_vec(),
            _ => children.to_vec(),
        }
    }

    /// Lower a bound numeric argument to typed IR and record it for later formals'
    /// default expressions. A formal's default (`input logic b = a + 1`) is written in
    /// the callee's scope and may name earlier formals, so it is lowered under a
    /// context that maps those formals to their already-lowered arguments.
    pub(in super::super) fn lower_bound_arg(
        &mut self,
        scope_path: &str,
        formals: &[(NodeId, bool)],
        bound: &[BoundArg],
        idx: usize,
        arg_irs: &mut Vec<Option<IrExpr>>,
    ) -> Result<IrExpr, String> {
        let (w, s, two_state) = (bound[idx].width, bound[idx].signed, bound[idx].two_state);
        let e_ir = if bound[idx].is_default {
            let mut arg_read: HashMap<NodeId, ArgMap> = HashMap::new();
            let mut arg_ir: HashMap<NodeId, IrExpr> = HashMap::new();
            for (j, (io, _)) in formals.iter().enumerate().take(idx) {
                if let Some(ir) = &arg_irs[j] {
                    let (wj, sj) = (bound[j].width, bound[j].signed);
                    arg_read.insert(
                        *io,
                        ArgMap {
                            width: wj,
                            signed: sj,
                            two_state: bound[j].two_state,
                        },
                    );
                    arg_ir.insert(*io, ir.clone());
                }
            }
            let temp_func = FuncCtx {
                name: String::new(),
                is_task: false,
                ret: None,
                arg_read,
                arg_ir,
                event_args: HashMap::new(),
                arg_dependencies: HashMap::new(),
                arg_write: HashMap::new(),
                arg_lhs: HashMap::new(),
                const_refs: HashSet::new(),
                const_ref_lhs: HashMap::new(),
                persistent: HashMap::new(),
                chandle_read: HashMap::new(),
                chandle_write: HashMap::new(),
                process_read: HashMap::new(),
                process_write: HashMap::new(),
                string_read: HashMap::new(),
                string_write: HashMap::new(),
                string_addr: HashMap::new(),
                locals: HashMap::new(),
                ret_node: None,
                class_receiver: None,
                // Formal defaults carry exact references to the same formal
                // NodeIds used as keys above. Avoid remapping them through an
                // executable function context while arguments are being
                // assembled.
                def_node: None,
            };
            let saved = self.func.take();
            self.func = Some(temp_func);
            let res = self.lower_expr(scope_path, bound[idx].expr);
            self.func = saved;
            res?
        } else {
            match self.lower_bitstream_source(scope_path, bound[idx].expr)? {
                Some(value) => value,
                None => self.lower_expr(scope_path, bound[idx].expr)?,
            }
        };
        let e_ir = apply_assignment_expression_width(e_ir, w);
        let conv_ir = if bound[idx].real {
            IrExpr::new(
                IrExprKind::CastToReal {
                    a: Box::new(e_ir),
                    shortreal: bound[idx].shortreal,
                },
                0,
                false,
                None,
            )
        } else {
            ir_to_storage(e_ir, w, s, two_state)?
        };
        if arg_irs.len() <= idx {
            arg_irs.resize(idx + 1, None);
        }
        arg_irs[idx] = Some(conv_ir.clone());
        Ok(conv_ir)
    }

    pub(in super::super) fn ir_constant_i128(value: &IrExpr) -> Option<i128> {
        let IrExprKind::Const(value) = value.kind() else {
            return None;
        };
        if value.real_value().is_some()
            || value.x_mask().iter().any(|mask| *mask != 0)
            || value.z_mask().iter().any(|mask| *mask != 0)
            || value.width() > 128
        {
            return None;
        }
        let low = value.bits().first().copied().unwrap_or(0) as u128;
        let high = value.bits().get(1).copied().unwrap_or(0) as u128;
        let raw = low | (high << 64);
        if value.signed() && value.width() < 128 && value.width() != 0 {
            let sign = 1u128 << (value.width() - 1);
            if raw & sign != 0 {
                return Some((raw | (!0u128 << value.width())) as i128);
            }
        }
        Some(raw as i128)
    }

    pub(in super::super) fn array_constant_linear_index(
        array: &ArrayInfo,
        indices: &[IrExpr],
    ) -> Option<u64> {
        if indices.len() != array.dims.len() {
            return None;
        }
        let mut linear = 0u64;
        for ((left, right), index) in array.dims.iter().zip(indices) {
            let index = Self::ir_constant_i128(index)?;
            let lo = i128::from((*left).min(*right));
            let hi = i128::from((*left).max(*right));
            if index < lo || index > hi {
                return None;
            }
            let offset = if left >= right {
                i128::from(*left) - index
            } else {
                index - i128::from(*left)
            };
            let extent = (i64::from(*left) - i64::from(*right)).unsigned_abs() + 1;
            linear = linear.checked_mul(extent)?.checked_add(offset as u64)?;
        }
        Some(linear)
    }

    /// Lower a `ref` actual to a checked canonical descriptor.  Unlike an
    /// output/inout binding this never creates a temporary or a writeback:
    /// the descriptor names the caller's original storage directly.
    fn lower_ref_actual_lhs(&mut self, scope_path: &str, node: NodeId) -> Result<IrLhs, String> {
        if let Some(lhs) = self.fixed_reference_lhs(scope_path, node)? {
            return Ok(lhs);
        }
        let Some(function) = self.func.as_ref() else {
            return match self.fixed_storage_lhs(scope_path, node)? {
                Some(lhs) => Ok(lhs),
                None => self.lower_lhs(scope_path, node),
            };
        };
        let target = self.canonical_func_target(node).unwrap_or(node);
        let target = if function.const_refs.contains(&target) {
            Some(target)
        } else {
            let name = self.node(node).name.as_str();
            function
                .const_refs
                .iter()
                .find(|formal| self.node(**formal).name == name)
                .copied()
        };
        let Some(target) = target else {
            return match self.fixed_storage_lhs(scope_path, node)? {
                Some(lhs) => Ok(lhs),
                None => self.lower_lhs(scope_path, node),
            };
        };
        self.lower_const_ref_lhs(target, scope_path)
    }

    pub(super) fn lower_const_ref_lhs(
        &self,
        target: NodeId,
        scope_path: &str,
    ) -> Result<IrLhs, String> {
        let node = target;
        let function = self.func.as_ref().ok_or("const ref outside activation")?;
        if let Some(lhs) = function.const_ref_lhs.get(&target) {
            return self.lhs_to_ir(lhs.clone());
        }
        let Some(arg) = function.arg_ir.get(&target) else {
            return Err(format!(
                "const ref actual `{}` has no canonical descriptor in `{scope_path}`",
                self.node(node).name
            ));
        };
        let IrExprKind::FormalRead(index) = arg.kind() else {
            return Err(format!(
                "const ref actual `{}` has no canonical descriptor in `{scope_path}`",
                self.node(node).name
            ));
        };
        let info = function.arg_read.get(&target).ok_or_else(|| {
            format!(
                "const ref actual `{}` has no type metadata in `{scope_path}`",
                self.node(node).name
            )
        })?;
        Ok(IrLhs::Ref {
            addr: format!("r{index}"),
            width: info.width,
            signed: info.signed,
            two_state: info.two_state,
            const_ref: true,
            bit: None,
        })
    }

    /// Bind a `real`/`shortreal` reference formal to the actual's numeric
    /// storage cell. The callee reads and writes that `double` directly, so a
    /// write notifies the cell's waiters immediately and no value ever passes
    /// through a packed (bit-pattern) representation. Only stable storage is
    /// admitted here: variables, locals, formals, forwarded references and
    /// fixed unpacked-array elements. Resizable-container elements need
    /// retained cells and are rejected explicitly.
    fn lower_real_ref_arg(
        &mut self,
        scope_path: &str,
        bound: &BoundArg,
        const_ref: bool,
    ) -> Result<IrCallArg, String> {
        if let Some(argument) =
            self.real_element_ref(scope_path, bound.expr, bound.shortreal, const_ref)?
        {
            return Ok(argument);
        }
        if self.container_of_ref_actual(bound.expr) {
            return Err(format!(
                "ref actual in `{scope_path}` names a real resizable-container element, \
                 which has no retained reference cell"
            ));
        }
        let lhs = self.lower_ref_actual_lhs(scope_path, bound.expr)?;
        let read = self.lower_expr(scope_path, bound.expr)?;
        let mismatch =
            || format!("ref actual type does not exactly match formal in `{scope_path}`");
        if !read.is_real() {
            return Err(mismatch());
        }
        let shortreal = match &lhs {
            IrLhs::Whole(index) => {
                let signal = &self.model.signals[*index];
                if signal.net_driver.is_some() || !signal.net_alias.is_empty() {
                    return Err(format!("ref actual in `{scope_path}` must be a variable"));
                }
                match signal.ty {
                    IrType::Real { shortreal } => Some(shortreal),
                    IrType::Packed { .. } => return Err(mismatch()),
                }
            }
            IrLhs::WholeRef {
                width: 0,
                shortreal,
                ..
            } => Some(*shortreal),
            IrLhs::ArrayElem {
                arr,
                elem_sel: IrElemSel::Whole,
                ..
            } if self.model.arrays[*arr].real => Some(self.model.arrays[*arr].shortreal),
            // A forwarded real reference keeps the type the frontend matched.
            IrLhs::Ref {
                width: 0,
                bit: None,
                ..
            } => None,
            _ => {
                return Err(format!(
                    "ref actual in `{scope_path}` must be a real variable or unpacked element"
                ))
            }
        };
        if shortreal.is_some_and(|shortreal| shortreal != bound.shortreal) {
            return Err(mismatch());
        }
        let actual_const = matches!(
            lhs,
            IrLhs::Ref {
                const_ref: true,
                ..
            }
        );
        if actual_const && !const_ref {
            return Err(format!(
                "const ref actual cannot bind to writable ref formal in `{scope_path}`"
            ));
        }
        Ok(IrCallArg::RefAddr {
            addr: "typed_real_reference".to_owned(),
            width: 0,
            signed: false,
            two_state: false,
            const_ref: actual_const,
            lhs: Box::new(lhs),
            read: Box::new(read),
            stop_unselected: None,
        })
    }

    /// Whether `formal` is a `ref` or `const ref` subroutine argument.
    pub(in super::super) fn is_ref_formal(&self, formal: NodeId) -> bool {
        matches!(
            self.kind(formal),
            NodeKind::FuncArg {
                direction: DbDirection::Ref,
                ..
            }
        )
    }

    /// Whether a ref actual selects an element of a resizable container.
    fn container_of_ref_actual(&self, node: NodeId) -> bool {
        match self.kind(node) {
            NodeKind::Expr(
                ExprKind::BitSelect { base, .. } | ExprKind::ArraySelect { base, .. },
            ) => self.container_of_select(node, *base).is_some(),
            _ => false,
        }
    }

    /// A `ref` actual selecting a dynamic-array element or an associative
    /// entry binds a retained element cell, like a queue element: the cell
    /// follows the element until an operation outdates it (SV 13.5.2).
    fn lower_keyed_element_ref(
        &mut self,
        scope_path: &str,
        bound: &BoundArg,
        const_ref: bool,
    ) -> Result<Option<IrCallArg>, String> {
        let container = self
            .element_select(bound.expr)
            .map(|(container, _)| container);
        let Some(container) = container.map(|container| container.ir).filter(|container| {
            matches!(
                self.model.containers[*container].kind,
                IrContainerKind::Dynamic | IrContainerKind::Associative { .. }
            )
        }) else {
            return Ok(None);
        };
        let IrContainerElement::Packed {
            width,
            signed,
            two_state,
        } = self.model.containers[container].element
        else {
            return Err(format!(
                "ref actual element of `{}` in `{scope_path}` must have a packed integral type",
                self.model.containers[container].c_name
            ));
        };
        if (width, signed, two_state) != (bound.width, bound.signed, bound.two_state) {
            return Err(format!(
                "ref actual type does not exactly match formal in `{scope_path}`"
            ));
        }
        let read = self.lower_expr(scope_path, bound.expr)?;
        let IrExprKind::Container(operation) = read.kind() else {
            return Err(format!(
                "ref actual element in `{scope_path}` has no container element read"
            ));
        };
        if !matches!(
            operation.as_ref(),
            IrContainerExpr::Get { container: read, .. }
                | IrContainerExpr::GetString { container: read, .. } if *read == container
        ) {
            return Err(format!(
                "ref actual element in `{scope_path}` has no container element read"
            ));
        }
        let lhs = IrLhs::WholeRef {
            // Dependency/type placeholder only; the read keeps the container
            // and selector for retained-cell emission.
            addr: format!("&{}", self.model.containers[container].c_name),
            width,
            signed,
            two_state,
            shortreal: false,
        };
        Ok(Some(IrCallArg::RefAddr {
            addr: "typed_element_reference".to_owned(),
            width,
            signed,
            two_state,
            const_ref,
            lhs: Box::new(lhs),
            read: Box::new(read),
            stop_unselected: None,
        }))
    }

    /// The descriptor argument of a `ref` formal. A failure names the
    /// actual's source location unless it already names one.
    pub(in super::super) fn lower_ref_arg(
        &mut self,
        scope_path: &str,
        bound: &BoundArg,
        const_ref: bool,
        ref_static: bool,
    ) -> Result<IrCallArg, String> {
        self.lower_ref_descriptor(scope_path, bound, const_ref, ref_static)
            .map_err(|error| {
                let file = self.node(bound.expr).file.as_deref();
                if crate::sim::codegen::error::is_located(&error)
                    || file.is_none_or(|file| error.contains(file))
                {
                    error
                } else {
                    crate::sim::codegen::error::located(&self.source_location(bound.expr), error)
                }
            })
    }

    fn lower_ref_descriptor(
        &mut self,
        scope_path: &str,
        bound: &BoundArg,
        const_ref: bool,
        ref_static: bool,
    ) -> Result<IrCallArg, String> {
        if bound.is_default {
            return Err(format!(
                "ref formal cannot use a default argument in `{scope_path}`"
            ));
        }
        if ref_static {
            let target = match self.kind(bound.expr) {
                NodeKind::Var { .. } => Some(bound.expr),
                NodeKind::Expr(ExprKind::Ref { target }) => *target,
                NodeKind::Expr(
                    ExprKind::BitSelect { base, .. }
                    | ExprKind::PartSelect { base, .. }
                    | ExprKind::IndexedPartSelect { base, .. }
                    | ExprKind::ArraySelect { base, .. },
                ) => match self.kind(*base) {
                    NodeKind::Expr(ExprKind::Ref { target }) => *target,
                    NodeKind::Var { .. } | NodeKind::Array { .. } => Some(*base),
                    _ => None,
                },
                _ => None,
            }
            .map(|target| self.canonical_func_target(target).unwrap_or(target));
            match target.map(|target| self.db.variable_lifetime(target)) {
                Some(VariableLifetime::Static) => {}
                Some(VariableLifetime::Automatic) => {
                    return Err(format!(
                        "ref static actual in `{scope_path}` cannot bind automatic storage"
                    ));
                }
                Some(VariableLifetime::Unavailable) | None => {
                    return Err(format!(
                        "ref static actual in `{scope_path}` has unavailable storage lifetime"
                    ));
                }
            }
        }

        if bound.real {
            return self.lower_real_ref_arg(scope_path, bound, const_ref);
        }

        // A packed member of a native record: a store must reach the record's
        // container, and the selection is the one made at the call.
        let packed = IrElementRefKind::Packed {
            width: bound.width,
            signed: bound.signed,
            two_state: bound.two_state,
        };
        if let Some(argument) = self.member_ref(scope_path, bound.expr, packed, const_ref)? {
            return Ok(argument);
        }

        // Queue elements cannot be represented by a stable `sv4_t *`: any
        // structural queue edit can reallocate or shift the backing storage.
        // Bind a retained element cell while evaluating the actual. Removal
        // detaches that cell without changing its value or other ref aliases.
        let queue_actual = match self.kind(bound.expr) {
            NodeKind::Expr(ExprKind::BitSelect { base, index }) => self
                .container_of_select(bound.expr, *base)
                .filter(|container| {
                    matches!(
                        self.model.containers[container.ir].kind,
                        IrContainerKind::Queue { .. }
                    )
                })
                .map(|container| (container.ir, *index)),
            NodeKind::Expr(ExprKind::ArraySelect { base, indices }) if indices.len() == 1 => self
                .container_of_select(bound.expr, *base)
                .filter(|container| {
                    matches!(
                        self.model.containers[container.ir].kind,
                        IrContainerKind::Queue { .. }
                    )
                })
                .map(|container| (container.ir, indices[0])),
            _ => None,
        };
        if queue_actual.is_none() {
            if let Some(argument) = self.lower_keyed_element_ref(scope_path, bound, const_ref)? {
                return Ok(argument);
            }
        }
        if let Some((container, index_node)) = queue_actual {
            let (width, signed, two_state) = match self.model.containers[container].element {
                IrContainerElement::Packed {
                    width,
                    signed,
                    two_state,
                } => (width, signed, two_state),
                _ => {
                    return Err(format!(
                        "ref actual queue element in `{scope_path}` must have a packed integral type"
                    ));
                }
            };
            if width == 0 {
                return Err(format!(
                    "ref actual queue element in `{scope_path}` has zero width"
                ));
            }
            if (width, signed, two_state) != (bound.width, bound.signed, bound.two_state) {
                return Err(format!(
                    "ref actual type does not exactly match formal in `{scope_path}`"
                ));
            }
            let index = self.lower_queue_index(scope_path, container, index_node)?;
            let lhs = IrLhs::WholeRef {
                // Dependency/type placeholder only. The typed read below keeps
                // the queue identity and selector for retained-cell emission.
                addr: format!("&{}", self.model.containers[container].c_name),
                width,
                signed,
                two_state,
                shortreal: false,
            };
            let read = IrExpr::new(
                IrExprKind::Container(Box::new(IrContainerExpr::Get {
                    container,
                    index: Box::new(index),
                })),
                width,
                signed,
                None,
            );
            return Ok(IrCallArg::RefAddr {
                addr: "typed_queue_reference".to_owned(),
                width,
                signed,
                two_state,
                const_ref,
                lhs: Box::new(lhs),
                read: Box::new(read),
                stop_unselected: None,
            });
        }

        let lhs = self.lower_ref_actual_lhs(scope_path, bound.expr)?;
        let read = self.lower_expr(scope_path, bound.expr)?;
        fn is_const(lhs: &IrLhs) -> bool {
            match lhs {
                IrLhs::Ref { const_ref, .. } => *const_ref,
                IrLhs::PackedSelect { target, .. } | IrLhs::TaggedSelect { target, .. } => {
                    is_const(target)
                }
                IrLhs::Stream { parts, .. } => parts.iter().any(|(part, _)| is_const(part)),
                _ => false,
            }
        }
        let actual_const = is_const(&lhs);
        if actual_const && !const_ref {
            return Err(format!(
                "const ref actual cannot bind to writable ref formal in `{scope_path}`"
            ));
        }
        let (width, signed, two_state) = match &lhs {
            IrLhs::Whole(index)
            | IrLhs::Bit(index, ..)
            | IrLhs::Part(index, ..)
            | IrLhs::IdxPart(index, ..) => {
                let signal = &self.model.signals[*index];
                if signal.net_driver.is_some() || !signal.net_alias.is_empty() {
                    return Err(format!("ref actual in `{scope_path}` must be a variable"));
                }
                let IrType::Packed { two_state, .. } = signal.ty else {
                    return Err(format!("ref actual in `{scope_path}` must be integral"));
                };
                let selected_two_state = match &lhs {
                    IrLhs::Bit(_, _, state)
                    | IrLhs::Part(_, _, _, state)
                    | IrLhs::IdxPart(_, _, _, _, _, state) => *state,
                    _ => two_state,
                };
                (read.width, read.signed, selected_two_state)
            }
            IrLhs::WholeRef {
                width,
                signed,
                two_state,
                ..
            }
            | IrLhs::Ref {
                width,
                signed,
                two_state,
                bit: None,
                ..
            } => (*width, *signed, *two_state),
            IrLhs::ArrayElem { arr, .. } => {
                (read.width, read.signed, self.model.arrays[*arr].two_state)
            }
            IrLhs::PackedSelect { .. } => {
                // A whole module-ref variable can have selected canonical
                // storage without making the source actual a packed select.
                let whole_port_actual = match self.kind(bound.expr) {
                    NodeKind::Var { .. } => self.signal_of(bound.expr),
                    NodeKind::Expr(ExprKind::Ref {
                        target: Some(target),
                    }) => self.signal_of(*target),
                    NodeKind::Expr(ExprKind::HierPath { .. })
                        if self.packed_member_info(bound.expr).is_none() =>
                    {
                        self.hier_path_signal(bound.expr)
                    }
                    _ => None,
                }
                .is_some_and(|signal| self.reference_signals.contains_key(&signal.ir))
                    && self.reference_lhs_is_variable(&lhs);
                if !whole_port_actual && !self.fixed_ref_is_legal(scope_path, bound.expr)? {
                    return Err(
                        "packed members and selections cannot be passed by reference".to_owned(),
                    );
                }
                (
                    read.width,
                    read.signed,
                    self.db.is_two_state_type(bound.expr),
                )
            }
            IrLhs::TaggedSelect { .. } => {
                if !self.reference_lhs_is_variable(&lhs) {
                    return Err(format!("ref actual in `{scope_path}` must be a variable"));
                }
                (
                    read.width,
                    read.signed,
                    self.db.is_two_state_type(bound.expr),
                )
            }
            IrLhs::Ref { bit: Some(_), .. } => {
                return Err("packed bit selects cannot be passed by reference".to_owned())
            }
            IrLhs::Stream { .. } => {
                if !self.query_descriptor(bound.expr).is_some_and(|descriptor| {
                    matches!(
                        descriptor.shape,
                        TypeShape::FixedArray { .. } | TypeShape::Aggregate(_)
                    )
                }) {
                    return Err(format!(
                        "streaming concatenation is not a legal ref actual in `{scope_path}`"
                    ));
                }
                (
                    read.width,
                    read.signed,
                    self.db.is_two_state_type(bound.expr),
                )
            }
        };
        if width == 0 || (width, signed, two_state) != (bound.width, bound.signed, bound.two_state)
        {
            return Err(format!(
                "ref actual type does not exactly match formal in `{scope_path}`"
            ));
        }

        Ok(IrCallArg::RefAddr {
            addr: "typed_reference".to_owned(),
            width,
            signed,
            two_state,
            const_ref: actual_const,
            lhs: Box::new(lhs),
            read: Box::new(read),
            stop_unselected: None,
        })
    }

    /// Lower a caller-side output/inout temp initializer from an already
    /// evaluated actual read.  Callers use this after freezing selected-LHS
    /// indices so copy-in and copy-out share one actual identity.
    pub(in super::super) fn lower_call_temp_init_from_expr(
        &self,
        io: NodeId,
        b: &BoundArg,
        e: Option<IrExpr>,
    ) -> Result<Option<IrExpr>, String> {
        match self.kind(io) {
            NodeKind::FuncArg {
                direction: DbDirection::Inout,
                ..
            } => {
                let e = e.ok_or_else(|| {
                    "inout subroutine actual has no caller-side input value".to_owned()
                })?;
                let e = apply_assignment_expression_width(e, b.width);
                let conv = if b.real {
                    IrExpr::new(
                        IrExprKind::CastToReal {
                            a: Box::new(e),
                            shortreal: b.shortreal,
                        },
                        0,
                        false,
                        None,
                    )
                } else {
                    ir_to_storage(e, b.width, b.signed, b.two_state)?
                };
                Ok(Some(conv))
            }
            _ => Ok(None),
        }
    }

    /// Resolve a whole native string actual to its caller-owned C slot.
    pub(in super::super) fn lower_string_actual_address(
        &mut self,
        path: &str,
        actual: NodeId,
    ) -> Result<String, String> {
        let actual = match self.kind(actual) {
            NodeKind::Expr(ExprKind::Cast { operand, ty, .. }) if ty.kind == "string" => *operand,
            _ => actual,
        };
        if matches!(
            self.kind(actual),
            NodeKind::Expr(ExprKind::BitSelect { .. })
        ) {
            return Err(format!(
                "string output/ref actual in `{path}` must be a whole string lvalue"
            ));
        }
        if let Some(index) = self.object_of(path, actual) {
            let object = self
                .model
                .objects
                .get(index)
                .ok_or_else(|| "string object index is out of bounds".to_owned())?;
            if object.ty != IrObjectType::String {
                return Err(format!("actual in `{path}` is not string storage"));
            }
            return Ok(format!("&{}", object.c_name));
        }
        if let Some((_, name)) = self.lexical_proc_string_local(actual) {
            return Ok(format!("&{name}"));
        }
        if let Some(name) = self.class_field_string_lvalue(path, actual)? {
            return Ok(format!("&{name}"));
        }
        let target = match self.kind(actual) {
            NodeKind::Expr(ExprKind::Ref { target }) => *target,
            _ => Some(actual),
        };
        let target = self.func.as_ref().and_then(|function| {
            target
                .and_then(|target| {
                    function
                        .string_write
                        .get(&target)
                        .cloned()
                        .or_else(|| function.string_addr.get(&target).cloned())
                })
                .or_else(|| {
                    matches!(
                        self.kind(actual),
                        NodeKind::Expr(ExprKind::Ref { target: None })
                    )
                    .then(|| {
                        function
                            .string_write
                            .iter()
                            .find(|(target, _)| self.node(**target).name == self.node(actual).name)
                            .map(|(_, value)| value.clone())
                            .or_else(|| {
                                function
                                    .string_addr
                                    .iter()
                                    .find(|(target, _)| {
                                        self.node(**target).name == self.node(actual).name
                                    })
                                    .map(|(_, value)| value.clone())
                            })
                    })
                    .flatten()
                })
        });
        target
            .map(|target| format!("&{target}"))
            .ok_or_else(|| format!("string output/ref actual in `{path}` is not a writable lvalue"))
    }

    /// Reject a string output/inout or mutable-ref actual that is only a
    /// readable const-ref alias.  Address formation itself remains available
    /// for const-ref formals and therefore must not perform this check.
    pub(in super::super) fn ensure_string_actual_writable(
        &self,
        path: &str,
        actual: NodeId,
    ) -> Result<(), String> {
        let actual = match self.kind(actual) {
            NodeKind::Expr(ExprKind::Cast { operand, ty, .. }) if ty.kind == "string" => *operand,
            _ => actual,
        };
        if let Some(index) = self.object_of(path, actual) {
            let object = self
                .model
                .objects
                .get(index)
                .ok_or_else(|| "string object index is out of bounds".to_owned())?;
            return if object.ty == IrObjectType::String {
                Ok(())
            } else {
                Err(format!("actual in `{path}` is not string storage"))
            };
        }
        let target = match self.kind(actual) {
            NodeKind::Expr(ExprKind::Ref { target }) => *target,
            _ => Some(actual),
        };
        let writable = self.func.as_ref().is_some_and(|function| {
            target
                .and_then(|target| function.string_write.get(&target))
                .is_some()
                || (matches!(
                    self.kind(actual),
                    NodeKind::Expr(ExprKind::Ref { target: None })
                ) && function
                    .string_write
                    .keys()
                    .any(|target| self.node(*target).name == self.node(actual).name))
        });
        if writable
            || self.lexical_proc_string_local(actual).is_some()
            || self.native_leaf_kind(actual) == Some(IrClassFieldType::String)
            || self.element_leaf_kind(actual) == Some(IrClassFieldType::String)
            || self.class_field_target(actual).is_some()
        {
            Ok(())
        } else if self.container_of_ref_actual(actual) {
            Err(format!(
                "string element `{}` of a queue, dynamic or associative array as a ref actual, an output or inout actual or an input destination in `{path}` is not supported (SIM-008)",
                self.message_text(actual, "?")
            ))
        } else {
            Err(format!(
                "string output/ref actual in `{path}` is a const-ref or non-writable lvalue"
            ))
        }
    }

    /// Lower one output/inout actual's copy-out target once. A streaming
    /// concatenation whose `with` range is runtime-valued or partly outside
    /// its bounds needs the checked unpack of a `StreamAssign` (SV 11.4.14.4),
    /// and the formal's value is unpacked after the callee returns. Every
    /// other actual keeps its ordinary lvalue. `selectors` says when the
    /// target's selectors, keys and lvalue coordinates are evaluated.
    #[allow(clippy::type_complexity)]
    pub(in super::super) fn lower_call_writeback(
        &mut self,
        path: &str,
        actual: NodeId,
        tag: &str,
        read_actual: bool,
        selectors: TargetSelectors,
    ) -> Result<
        (
            CallWriteback,
            Option<IrExpr>,
            Vec<(String, u32, bool, bool, IrExpr)>,
        ),
        String,
    > {
        let mode = super::super::containers::StreamTargetMode::CopyOut;
        if let Some(plan) = self.stream_mixed_targets(path, actual, mode, Operation::Assignment)? {
            if read_actual {
                // The frontend admits a stream only as an assignment target or
                // source, never as an inout actual.
                return Err(format!(
                    "streaming concatenation inout actual in `{path}` is not supported"
                ));
            }
            let mut captures = Vec::new();
            let plan = match selectors {
                TargetSelectors::AtCall => {
                    let mut sequence = 0usize;
                    self.freeze_stream_targets(plan, tag, &mut sequence, &mut captures)?
                }
                TargetSelectors::AtCopyOut => plan,
            };
            return Ok((CallWriteback::Stream(plan), None, captures));
        }
        if let Some((writeback, read)) =
            self.container_element_writeback(path, actual, tag, read_actual, selectors)?
        {
            return Ok((writeback, read, Vec::new()));
        }
        let (lhs, read, captures) =
            self.lower_call_actual(path, actual, tag, read_actual, selectors)?;
        Ok((CallWriteback::Lhs(lhs), read, captures))
    }

    /// Freeze every selector and lvalue coordinate of a checked streaming
    /// copy-out into caller locals, in target order.
    fn freeze_stream_targets(
        &self,
        mut plan: super::super::containers::StreamTargetPlan,
        tag: &str,
        sequence: &mut usize,
        captures: &mut Vec<(String, u32, bool, bool, IrExpr)>,
    ) -> Result<super::super::containers::StreamTargetPlan, String> {
        let freeze = |expr: &mut IrExpr,
                      sequence: &mut usize,
                      captures: &mut Vec<(String, u32, bool, bool, IrExpr)>|
         -> Result<(), String> {
            if expr.is_real() {
                return Err(format!(
                    "real-valued selector in subroutine output actual `{tag}` is not supported"
                ));
            }
            let name = format!("_call_idx_{tag}_{}", *sequence);
            *sequence += 1;
            let frozen = IrExpr::new(
                IrExprKind::LocalRead(name.clone()),
                expr.width,
                expr.signed,
                None,
            );
            let value = std::mem::replace(expr, frozen);
            captures.push((name, value.width, value.signed, false, value));
            Ok(())
        };
        let mut lhs_captures = Vec::new();
        for target in &mut plan.targets {
            let selector = match target {
                IrStreamTarget::Packed { lhs, .. } => {
                    *lhs = self
                        .freeze_call_lhs(lhs.clone(), tag, sequence, &mut lhs_captures)?
                        .0;
                    captures.append(&mut lhs_captures);
                    continue;
                }
                IrStreamTarget::FixedSelector { selector, .. } => selector,
                IrStreamTarget::FixedImageSelector {
                    target, selector, ..
                } => {
                    let frozen = self
                        .freeze_call_lhs(target.as_ref().clone(), tag, sequence, &mut lhs_captures)?
                        .0;
                    **target = frozen;
                    captures.append(&mut lhs_captures);
                    selector
                }
                IrStreamTarget::Container { .. } => {
                    return Err("resizable streaming copy-out target is not supported".into())
                }
            };
            match selector {
                crate::sim::ir::IrStreamSelector::Index(index) => {
                    freeze(index, sequence, captures)?
                }
                crate::sim::ir::IrStreamSelector::Range { left, right } => {
                    freeze(left, sequence, captures)?;
                    freeze(right, sequence, captures)?;
                }
                crate::sim::ir::IrStreamSelector::Indexed { base, width, .. } => {
                    freeze(base, sequence, captures)?;
                    freeze(width, sequence, captures)?;
                }
            }
        }
        Ok(plan)
    }

    /// Lower one output/inout actual once. With `TargetSelectors::AtCall`
    /// runtime selector expressions are captured in caller-side locals before
    /// the callee starts, and the returned read and writeback LHS use those
    /// locals. With `AtCopyOut` the LHS keeps its live selectors, which the
    /// copy-out evaluates after the callee returns; an inout's read captures
    /// them at the call, so they are evaluated twice.
    #[allow(clippy::type_complexity)]
    pub(in super::super) fn lower_call_actual(
        &mut self,
        path: &str,
        actual: NodeId,
        tag: &str,
        read_actual: bool,
        selectors: TargetSelectors,
    ) -> Result<
        (
            IrLhs,
            Option<IrExpr>,
            Vec<(String, u32, bool, bool, IrExpr)>,
        ),
        String,
    > {
        let mut lhs = match self.fixed_storage_lhs(path, actual)? {
            Some(lhs) => lhs,
            None => self.lower_lhs(path, actual)?,
        };
        // An element through a computed handle is located where the copy-in
        // reads it and again at the copy-out (decision VM-D1).
        if let Some(bindings) = self.take_placed_interface_bindings(actual) {
            lhs = self
                .target_after_bindings(lhs, bindings)
                .map_err(|error| self.locate_error(actual, error))?;
        }
        let mut captures = Vec::new();
        let mut sequence = 0usize;
        let (lhs, read) = match selectors {
            TargetSelectors::AtCall => {
                self.freeze_call_lhs(lhs, tag, &mut sequence, &mut captures)?
            }
            // An inout reads its actual at the call through a frozen copy of
            // the selectors, and writes the live LHS at the copy-out.
            TargetSelectors::AtCopyOut if read_actual => {
                let (_, read) =
                    self.freeze_call_lhs(lhs.clone(), tag, &mut sequence, &mut captures)?;
                (lhs, read)
            }
            TargetSelectors::AtCopyOut => (lhs, None),
        };
        let read = if read_actual {
            Some(match read {
                Some(read) => self.settle_two_state_select(actual, read),
                None => self.lower_expr(path, actual)?,
            })
        } else {
            None
        };
        Ok((lhs, read, captures))
    }

    /// Freeze typed lvalue coordinates once for calls, positional scatter, or ordering.
    /// The returned read stays live; only selectors, not storage values, are captured.
    pub(in super::super) fn freeze_call_lhs(
        &self,
        lhs: IrLhs,
        tag: &str,
        sequence: &mut usize,
        captures: &mut Vec<(String, u32, bool, bool, IrExpr)>,
    ) -> Result<(IrLhs, Option<IrExpr>), String> {
        let mut capture = |expr: IrExpr| -> Result<IrExpr, String> {
            if expr.is_real() {
                return Err(format!(
                    "real-valued selector in subroutine output/inout actual `{tag}` is not supported"
                ));
            }
            // A constant reads the same at the call and at copy-out; keeping
            // it lets the whole-array element writes stay one cell run.
            if matches!(expr.kind, IrExprKind::Const(_)) {
                return Ok(expr);
            }
            let name = format!("_call_idx_{tag}_{}", *sequence);
            *sequence += 1;
            let frozen = IrExpr::new(
                IrExprKind::LocalRead(name.clone()),
                expr.width,
                expr.signed,
                None,
            );
            captures.push((name, expr.width, expr.signed, false, expr));
            Ok(frozen)
        };
        let read_signal = |signal: usize| -> Result<IrExpr, String> {
            let ty = self
                .model
                .signals
                .get(signal)
                .ok_or_else(|| format!("subroutine actual signal {signal} is out of bounds"))?
                .ty;
            Ok(IrExpr::new(
                IrExprKind::SigRead(signal),
                ty.width(),
                ty.signed(),
                None,
            ))
        };
        match lhs {
            IrLhs::Whole(signal) => Ok((lhs, Some(read_signal(signal)?))),
            IrLhs::Bit(signal, index, two_state) => {
                let index = capture(*index)?;
                let read = IrExpr::new(
                    IrExprKind::BitSel {
                        base: Box::new(read_signal(signal)?),
                        idx: Box::new(index.clone()),
                    },
                    1,
                    false,
                    None,
                );
                Ok((IrLhs::Bit(signal, Box::new(index), two_state), Some(read)))
            }
            IrLhs::Part(signal, left, right, two_state) => {
                let width = left
                    .abs_diff(right)
                    .checked_add(1)
                    .and_then(|width| u32::try_from(width).ok())
                    .ok_or_else(|| "part-select width exceeds the supported range".to_string())?;
                let read = IrExpr::new(
                    IrExprKind::PartSel {
                        base: Box::new(read_signal(signal)?),
                        left,
                        right,
                    },
                    width,
                    false,
                    None,
                );
                Ok((IrLhs::Part(signal, left, right, two_state), Some(read)))
            }
            IrLhs::IdxPart(signal, base, width_expr, width, negative, two_state) => {
                let base = capture(*base)?;
                let width_expr = capture(*width_expr)?;
                let read = IrExpr::new(
                    IrExprKind::IdxPartSel {
                        base: Box::new(read_signal(signal)?),
                        base_idx: Box::new(base.clone()),
                        width_expr: Box::new(width_expr.clone()),
                        neg: negative,
                    },
                    width,
                    false,
                    None,
                );
                Ok((
                    IrLhs::IdxPart(
                        signal,
                        Box::new(base),
                        Box::new(width_expr),
                        width,
                        negative,
                        two_state,
                    ),
                    Some(read),
                ))
            }
            IrLhs::ArrayElem {
                arr,
                indices,
                elem_sel,
            } => {
                let array = self
                    .model
                    .arrays
                    .get(arr)
                    .ok_or_else(|| format!("subroutine actual array {arr} is out of bounds"))?;
                // A real element is a whole `double` cell (width 0); the
                // read and the copy-out use the ordinary real element path.
                if array.real && !matches!(elem_sel, IrElemSel::Whole) {
                    return Err(
                        "real unpacked-array output/inout actuals cannot select within an element"
                            .to_string(),
                    );
                }
                let indices = indices
                    .into_iter()
                    .map(&mut capture)
                    .collect::<Result<Vec<_>, _>>()?;
                let elem_sel = match elem_sel {
                    IrElemSel::PackedChain(steps) => IrElemSel::PackedChain(
                        steps
                            .into_iter()
                            .map(|step| {
                                Ok(crate::sim::ir::IrPackedSelect {
                                    base: capture(step.base)?,
                                    width: step.width,
                                })
                            })
                            .collect::<Result<Vec<_>, String>>()?,
                    ),
                    IrElemSel::Whole => IrElemSel::Whole,
                    IrElemSel::Part(left, right) => IrElemSel::Part(left, right),
                    IrElemSel::Bit(index) => IrElemSel::Bit(Box::new(capture(*index)?)),
                    IrElemSel::Indexed {
                        base,
                        width,
                        negative,
                    } => IrElemSel::Indexed {
                        base: Box::new(capture(*base)?),
                        width,
                        negative,
                    },
                };
                let (width, signed) = match elem_sel {
                    IrElemSel::Whole => (array.elem_width, array.signed),
                    IrElemSel::Part(left, right) => (
                        left.abs_diff(right)
                            .checked_add(1)
                            .and_then(|width| u32::try_from(width).ok())
                            .ok_or_else(|| {
                                "array element part-select width exceeds the supported range"
                                    .to_string()
                            })?,
                        false,
                    ),
                    IrElemSel::Bit(_) => (1, false),
                    IrElemSel::Indexed { width, .. } => (width, false),
                    IrElemSel::PackedChain(ref steps) => {
                        (steps.last().map_or(0, |step| step.width), false)
                    }
                };
                let read = IrExpr::new(
                    IrExprKind::ArrayRead {
                        arr,
                        indices: indices.clone(),
                        elem_sel: elem_sel.clone(),
                    },
                    width,
                    signed,
                    None,
                );
                Ok((
                    IrLhs::ArrayElem {
                        arr,
                        indices,
                        elem_sel,
                    },
                    Some(read),
                ))
            }
            IrLhs::PackedSelect {
                target,
                steps,
                signed,
                two_state,
            } => {
                // Freeze a selected root (e.g. an array cell) before its member
                // bounds. Each expression is captured only at this callsite.
                let (target, read) = self.freeze_call_lhs(*target, tag, sequence, captures)?;
                let mut frozen = Vec::with_capacity(steps.len());
                for step in steps {
                    let name = format!("_call_idx_{tag}_{}", *sequence);
                    *sequence += 1;
                    let width = step.base.width;
                    let signed = step.base.signed;
                    if step.base.is_real() {
                        return Err("packed formal selector must be integral".to_owned());
                    }
                    captures.push((name.clone(), width, signed, false, step.base));
                    frozen.push(crate::sim::ir::IrPackedSelect {
                        base: IrExpr::new(IrExprKind::LocalRead(name), width, signed, None),
                        width: step.width,
                    });
                }
                let steps = frozen;
                let read = read.map(|mut value| {
                    for (index, step) in steps.iter().cloned().enumerate() {
                        value = super::packed_formals::packed_step_read(value, step);
                        if index == 0 && two_state {
                            value = IrExpr::to_two_state(value);
                        }
                    }
                    let width = value.width;
                    IrExpr::resize_to(value, width, signed)
                });
                Ok((
                    IrLhs::PackedSelect {
                        target: Box::new(target),
                        steps,
                        signed,
                        two_state,
                    },
                    read,
                ))
            }
            IrLhs::TaggedSelect {
                target,
                steps,
                signed,
                two_state,
                location,
            } => {
                let (target, read) = self.freeze_call_lhs(*target, tag, sequence, captures)?;
                let mut frozen = Vec::with_capacity(steps.len());
                for step in steps {
                    let name = format!("_call_idx_{tag}_{}", *sequence);
                    *sequence += 1;
                    let width = step.selection.base.width;
                    let selector_signed = step.selection.base.signed;
                    if step.selection.base.is_real() {
                        return Err("tagged-union selector must be integral".to_owned());
                    }
                    captures.push((
                        name.clone(),
                        width,
                        selector_signed,
                        false,
                        step.selection.base,
                    ));
                    frozen.push(crate::sim::ir::IrTaggedSelectStep {
                        selection: crate::sim::ir::IrPackedSelect {
                            base: IrExpr::new(
                                IrExprKind::LocalRead(name),
                                width,
                                selector_signed,
                                None,
                            ),
                            width: step.selection.width,
                        },
                        two_state: step.two_state,
                        guard: step.guard,
                    });
                }
                let result_width = frozen.last().map_or(0, |step| step.selection.width);
                let read = read.map(|base| {
                    let value = IrExpr::new(
                        IrExprKind::TaggedSelect {
                            base: Box::new(base),
                            steps: frozen.clone(),
                            location: location.clone(),
                        },
                        result_width,
                        signed,
                        None,
                    );
                    if two_state {
                        IrExpr::to_two_state(value)
                    } else {
                        value
                    }
                });
                Ok((
                    IrLhs::TaggedSelect {
                        target: Box::new(target),
                        steps: frozen,
                        signed,
                        two_state,
                        location,
                    },
                    read,
                ))
            }
            lhs @ IrLhs::WholeRef { .. } => {
                let IrLhs::WholeRef {
                    addr,
                    width,
                    signed,
                    ..
                } = &lhs
                else {
                    unreachable!()
                };
                let kind = if let Some(name) = addr.strip_prefix('&') {
                    IrExprKind::LocalRead(name.to_owned())
                } else if let Some(index) =
                    addr.strip_prefix('o').and_then(|i| i.parse::<usize>().ok())
                {
                    IrExprKind::FormalRead(index)
                } else {
                    return Err(format!(
                        "output actual has no typed activation binding: {addr}"
                    ));
                };
                let read = IrExpr::new(kind, *width, *signed, None);
                Ok((lhs, Some(read)))
            }
            lhs @ IrLhs::Ref { .. } => {
                let IrLhs::Ref {
                    addr,
                    width,
                    signed,
                    bit,
                    ..
                } = &lhs
                else {
                    unreachable!()
                };
                if bit.is_some() {
                    return Ok((lhs, None));
                }
                let index = addr
                    .strip_prefix('r')
                    .and_then(|i| i.parse::<usize>().ok())
                    .ok_or_else(|| "reference actual has no typed formal binding".to_owned())?;
                let read = IrExpr::new(IrExprKind::FormalRead(index), *width, *signed, None);
                Ok((lhs, Some(read)))
            }
            IrLhs::Stream {
                parts,
                width,
                slice,
                direction,
            } => {
                let mut frozen_parts = Vec::with_capacity(parts.len());
                let mut read_parts = Vec::with_capacity(parts.len());
                let mut readable = slice == 1 && direction == IrStreamDirection::LeftToRight;
                for (part, part_width) in parts {
                    let (part, read) = self.freeze_call_lhs(part, tag, sequence, captures)?;
                    if let Some(read) = read {
                        read_parts.push(read);
                    } else {
                        readable = false;
                    }
                    frozen_parts.push((part, part_width));
                }
                let read = readable.then(|| {
                    IrExpr::new(IrExprKind::Concat { parts: read_parts }, width, false, None)
                });
                Ok((
                    IrLhs::Stream {
                        parts: frozen_parts,
                        width,
                        slice,
                        direction,
                    },
                    read,
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests;

/// When the selectors of an output/inout actual's target are evaluated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum TargetSelectors {
    /// Once, before the callee starts (a mailbox `ref` destination, Annex G.4).
    AtCall,
    /// When the formal's value is copied out after the callee returns, as an
    /// assignment to the actual would (decision S13-D1; 13.5 is silent).
    AtCopyOut,
}

/// Where an output/inout actual receives the formal's final value.
pub(in super::super) enum CallWriteback {
    Lhs(IrLhs),
    /// A checked streaming unpack whose selectors are already frozen.
    Stream(super::super::containers::StreamTargetPlan),
    /// One whole packed or real element of a resizable container; `prelude`
    /// freezes its keys before the call when they are evaluated at the call
    /// (SIM-008), and is empty otherwise.
    Container {
        container: usize,
        keys: super::super::containers::ElementKeys,
        element: IrContainerElement,
        prelude: Vec<IrStmt>,
        /// Bindings of the actual's own view through a computed handle, run
        /// again just before the store (decision VM-D1), and of the nested
        /// arrays an element below them crosses (decision EO-D3).
        rebind: Vec<IrStmt>,
        /// The changes of those nested arrays published after the store.
        publish: Vec<IrStmt>,
    },
}

impl CallWriteback {
    /// Statements that run before the call, such as frozen element keys.
    pub(in super::super) fn take_prelude(&mut self) -> Vec<IrStmt> {
        match self {
            Self::Container { prelude, .. } => std::mem::take(prelude),
            Self::Lhs(_) | Self::Stream(_) => Vec::new(),
        }
    }

    /// The copy-out statement writing `value` (the formal's storage) back.
    pub(in super::super) fn store(self, model: &IrModel, value: IrExpr) -> Result<IrStmt, String> {
        use super::super::containers::ElementKeys;
        Ok(match self {
            Self::Lhs(lhs) => IrStmt::Assign {
                rhs: apply_lhs_assignment_context(model, &lhs, value),
                lhs,
                nba: false,
            },
            Self::Stream(plan) => plan.assign(value, false),
            Self::Container {
                container,
                keys,
                element,
                rebind,
                publish,
                ..
            } => {
                let real = matches!(element, IrContainerElement::Real { .. });
                let value = if real {
                    super::super::ir_to_storage(value, 0, false, false)?
                } else {
                    super::super::ir_to_storage(
                        value,
                        element.width(),
                        element.signed(),
                        element.two_state(),
                    )?
                };
                let statement = match (keys, real) {
                    (ElementKeys::String(key), false) => IrContainerStmt::SetString {
                        container,
                        key,
                        value,
                    },
                    (ElementKeys::String(key), true) => IrContainerStmt::SetStringReal {
                        container,
                        key,
                        value,
                    },
                    (ElementKeys::Integral(indices), real) => {
                        match (<[IrExpr; 1]>::try_from(indices), real) {
                            (Ok([index]), false) => IrContainerStmt::Set {
                                container,
                                index,
                                value,
                            },
                            (Ok([index]), true) => IrContainerStmt::SetReal {
                                container,
                                index,
                                value,
                            },
                            (Err(indices), false) => IrContainerStmt::SetNested {
                                container,
                                indices,
                                value,
                            },
                            (Err(indices), true) => IrContainerStmt::SetNestedReal {
                                container,
                                indices,
                                value,
                            },
                        }
                    }
                };
                let statement = IrStmt::Container(Box::new(statement));
                if rebind.is_empty() && publish.is_empty() {
                    statement
                } else {
                    IrStmt::Block(
                        rebind
                            .into_iter()
                            .chain([statement])
                            .chain(publish)
                            .collect(),
                    )
                }
            }
        })
    }
}
