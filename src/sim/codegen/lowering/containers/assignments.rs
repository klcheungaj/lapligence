//! Assignments.

use super::super::expressions::ExpandedConditional;
use super::*;

/// `dst = c ? a : b` for dynamic arrays (including fixed-array views of
/// native elements), queues and associative arrays.
struct ContainerConditional {
    type_node: NodeId,
    dst: usize,
}

impl ExpandedConditional for ContainerConditional {
    type Operand = usize;

    fn nested(
        &mut self,
        cg: &mut Codegen<'_>,
        _path: &str,
        arm: NodeId,
    ) -> Result<Option<NodeId>, String> {
        // Any other conversion of an alternative has a lowering of its own.
        let arm = cg.class_array_upcast_operand(arm).unwrap_or(arm);
        Ok(cg.is_conditional(arm).then_some(arm))
    }

    fn assign(
        &mut self,
        cg: &mut Codegen<'_>,
        path: &str,
        dst: Option<&usize>,
        arm: NodeId,
    ) -> Result<IrStmt, String> {
        // A member of a record element read after an effect of the
        // condition is bound here, after the condition (decision EO-D4).
        // An ambiguous predicate lowers each alternative again beside the
        // lowering a known one assigns, so the bindings are kept. They are
        // taken first: the alternative's own staging below places fresh
        // bindings for each lowering at the alternative when the array it
        // reads is below one of them.
        let placed = cg.take_placed_interface_bindings(arm);
        let staged = cg.stage_conditional_arm(path, arm)?;
        let statement =
            cg.lower_container_into(path, self.type_node, *dst.unwrap_or(&self.dst), arm);
        let own = cg.take_placed_interface_bindings(arm);
        let statement = match staged {
            Some(mut bindings) => {
                cg.end_element_member_staging();
                bindings.extend(own.into_iter().flatten());
                bindings.push(statement?);
                IrStmt::Block(bindings)
            }
            None => match own {
                Some(mut bindings) => {
                    bindings.push(statement?);
                    IrStmt::Block(bindings)
                }
                None => statement?,
            },
        };
        if let Some(bindings) = placed {
            cg.repeated_member_bindings.insert(arm, bindings);
        }
        Ok(match cg.repeated_member_bindings.get(&arm) {
            Some(bindings) => {
                let mut statements = bindings.clone();
                statements.push(statement);
                IrStmt::Block(statements)
            }
            None => statement,
        })
    }

    fn evaluate(
        &mut self,
        cg: &mut Codegen<'_>,
        path: &str,
        arm: NodeId,
        out: &mut Vec<IrStmt>,
    ) -> Result<usize, String> {
        let value = self.declare_kept(cg, arm, out)?;
        out.push(self.assign(cg, path, Some(&value), arm)?);
        Ok(value)
    }

    fn reads_in_place(&mut self, _cg: &mut Codegen<'_>, _arm: NodeId) -> Result<bool, String> {
        Ok(false)
    }

    fn declare_kept(
        &mut self,
        cg: &mut Codegen<'_>,
        _node: NodeId,
        out: &mut Vec<IrStmt>,
    ) -> Result<usize, String> {
        let temporary = cg.container_temporary_like(self.dst);
        out.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(
            temporary,
        ))));
        Ok(temporary)
    }

    fn merge(
        &mut self,
        _cg: &mut Codegen<'_>,
        _path: &str,
        dst: Option<&usize>,
        left: &usize,
        right: &usize,
    ) -> Result<Vec<IrStmt>, String> {
        Ok(vec![IrStmt::Container(Box::new(IrContainerStmt::Merge {
            dst: *dst.unwrap_or(&self.dst),
            left: *left,
            right: *right,
        }))])
    }

    fn private_target(&self, _cg: &Codegen<'_>) -> Option<usize> {
        None
    }

    fn copy(
        &mut self,
        _cg: &mut Codegen<'_>,
        _path: &str,
        dst: Option<&usize>,
        src: &usize,
    ) -> Result<IrStmt, String> {
        Ok(IrStmt::Container(Box::new(IrContainerStmt::Copy {
            dst: *dst.unwrap_or(&self.dst),
            src: *src,
        })))
    }
}

impl<'a> Codegen<'a> {
    /// The whole queue, dynamic or associative array that `lhs` names, as
    /// the target of a blocking timing-controlled assignment; `None` for a
    /// fixed-array view, an element and an array no node resolves.
    pub(in super::super) fn timed_container_target(&self, lhs: NodeId) -> Option<usize> {
        self.container_of(self.p30_unwrap_cast(lhs))
            .map(|container| container.ir)
            .filter(|container| !self.is_fixed_view(*container))
    }

    /// `q = #d v` or `q = @(e) v` of the whole array `target`
    /// ([`Self::timed_container_target`]): the value is evaluated into a
    /// lexical copy before `wait` and replaces the array after it (SV 9.4.5).
    pub(in super::super) fn lower_container_timed_assignment(
        &mut self,
        path: &str,
        lhs: NodeId,
        target: usize,
        rhs: NodeId,
        wait: Vec<IrStmt>,
    ) -> Result<IrStmt, String> {
        let temporary = self.container_temporary_like(target);
        self.model.containers[temporary].initial_size = None;
        let mut statements = vec![IrStmt::Container(Box::new(IrContainerStmt::Declare(
            temporary,
        )))];
        // A pattern without `default:` keeps the array's default (SV
        // 7.9.11), as an untimed assignment does.
        if matches!(
            self.model.containers[target].kind,
            IrContainerKind::Associative { .. }
        ) {
            statements.push(IrStmt::Container(Box::new(IrContainerStmt::CopyDefault {
                dst: temporary,
                src: target,
            })));
        }
        statements.push(self.lower_container_into(path, lhs, temporary, rhs)?);
        statements.extend(wait);
        statements.push(IrStmt::Container(Box::new(IrContainerStmt::Copy {
            dst: target,
            src: temporary,
        })));
        Ok(IrStmt::Block(statements))
    }

    pub(in super::super) fn lower_container_assignment(
        &mut self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
        blocking: bool,
        op: Operation,
    ) -> Result<Option<IrStmt>, String> {
        // A staged nested element (`sq[k] = src`) is a whole container.
        if let Some(staged) = self.staged_nested_element(lhs) {
            if !blocking {
                return Err(format!(
                    "nonblocking assignment to nested resizable container element in {path} is illegal"
                ));
            }
            if op != Operation::Assignment {
                return Err(format!(
                    "compound assignment to nested resizable container element in {path} is not supported"
                ));
            }
            return self.lower_container_into(path, lhs, staged, rhs).map(Some);
        }
        // A string with storage of its own takes the byte as a string
        // variable does (`lower_object_assignment`).
        if let Some((element, byte)) = self.container_string_byte(lhs) {
            if self.is_container_string_expr(element)
                || self.native_member_select(path, element)?.is_some()
            {
                return self
                    .lower_container_string_byte_write(path, element, byte, rhs, blocking, op)
                    .map(Some);
            }
        }
        if let Some(statement) =
            self.lower_stream_container_assignment(path, lhs, rhs, blocking, op)?
        {
            return Ok(Some(statement));
        }
        if let Some(statement) =
            self.lower_stream_into_fixed_descriptor(path, lhs, rhs, blocking, op)?
        {
            return Ok(Some(statement));
        }
        if let Some(statement) = self.lower_stream_mixed_assignment(path, lhs, rhs, blocking, op)? {
            return Ok(Some(statement));
        }
        if let Some(statement) =
            self.lower_container_select_assignment(path, lhs, rhs, blocking, op)?
        {
            return Ok(Some(statement));
        }
        if !blocking {
            if op != Operation::Assignment {
                return Err(format!(
                    "compound nonblocking assignment in `{path}` is illegal"
                ));
            }
            if let Some(statement) = self.lower_fixed_view_nba(path, lhs, rhs, None)? {
                return Ok(Some(statement));
            }
        }
        if self.p30_fixed_array_assignment_candidate(lhs) {
            return self.lower_p30_fixed_array_assignment(path, lhs, rhs, blocking, op);
        }
        if self.is_container_record(lhs) {
            if !blocking {
                return Err(format!(
                    "nonblocking assignment to resizable container element in `{path}` is illegal"
                ));
            }
            if op != Operation::Assignment {
                return Err(format!(
                    "compound assignment to a record container element in `{path}` is not supported"
                ));
            }
            return self.lower_container_record_assignment(path, lhs, rhs);
        }
        if let Some((container, source_indices)) = self.container_element_path(lhs) {
            if source_indices.len() == 1
                && self
                    .container_element_type(container, 1)
                    .is_some_and(|element| matches!(element, IrContainerElement::Container { .. }))
            {
                if !blocking {
                    return Err(format!(
                        "nonblocking assignment to nested resizable container element in {path} is illegal"
                    ));
                }
                if op != Operation::Assignment {
                    return Err(format!(
                        "compound assignment to nested resizable container element in {path} is not supported"
                    ));
                }
                let indices = self.lower_container_path_indices(path, container, source_indices)?;
                let mut prelude = Vec::new();
                let source = self.nested_container_source(path, container, 1, rhs, &mut prelude)?;
                prelude.push(IrStmt::Container(Box::new(IrContainerStmt::SetContainer {
                    container,
                    indices,
                    source,
                })));
                return Ok(Some(IrStmt::Block(prelude)));
            }
            if source_indices.len() > 1 {
                if !blocking {
                    return Err(format!(
                        "nonblocking assignment to nested resizable container element in {path} is illegal"
                    ));
                }
                if op != Operation::Assignment {
                    let mut rhs_value = Some(self.lower_expr(path, rhs)?);
                    return self
                        .lower_container_element_update(path, lhs, &mut |path, current| {
                            let rhs_value = rhs_value
                                .take()
                                .ok_or("compound element update evaluated twice")?;
                            crate::sim::codegen::lowering::lower_compound_expr_ir(
                                path, op, current, rhs_value,
                            )
                        })
                        .map(Some);
                }
                let depth = source_indices.len();
                let element = self
                    .container_element_type(container, depth)
                    .ok_or_else(|| format!("invalid nested container write in {path}"))?;
                if let IrContainerElement::Container { .. } = element {
                    let indices =
                        self.lower_container_path_indices(path, container, source_indices)?;
                    let mut prelude = Vec::new();
                    let source =
                        self.nested_container_source(path, container, depth, rhs, &mut prelude)?;
                    prelude.push(IrStmt::Container(Box::new(IrContainerStmt::SetContainer {
                        container,
                        indices,
                        source,
                    })));
                    return Ok(Some(IrStmt::Block(prelude)));
                }
                let indices = self.lower_container_path_indices(path, container, source_indices)?;
                let operation = match &element {
                    IrContainerElement::Packed { .. } => IrContainerStmt::SetNested {
                        container,
                        indices,
                        value: self.lower_container_value_for_element(path, &element, rhs)?,
                    },
                    IrContainerElement::Real { .. } => IrContainerStmt::SetNestedReal {
                        container,
                        indices,
                        value: self.lower_expr(path, rhs)?,
                    },
                    IrContainerElement::String => IrContainerStmt::SetNestedString {
                        container,
                        indices,
                        value: self.lower_string(path, rhs)?,
                    },
                    element if element.is_handle() => IrContainerStmt::SetNestedChandle {
                        container,
                        indices,
                        value: self.lower_container_handle(path, element, rhs)?,
                    },
                    _ => {
                        return Err(format!(
                            "nested resizable container write in {path} has an unsupported element type"
                        ))
                    }
                };
                return Ok(Some(IrStmt::Container(Box::new(operation))));
            }
        }
        let selected = self.element_select(lhs);
        if let Some((container, index)) = selected {
            if !blocking {
                return Err(format!(
                    "nonblocking assignment to resizable container element in `{path}` is illegal"
                ));
            }
            if op != Operation::Assignment {
                let mut rhs_value = Some(self.lower_expr(path, rhs)?);
                return self
                    .lower_container_element_update(path, lhs, &mut |path, current| {
                        let rhs_value = rhs_value
                            .take()
                            .ok_or("compound element update evaluated twice")?;
                        crate::sim::codegen::lowering::lower_compound_expr_ir(
                            path, op, current, rhs_value,
                        )
                    })
                    .map(Some);
            }
            if self
                .container_element_type(container.ir, 1)
                .is_some_and(|element| matches!(element, IrContainerElement::Container { .. }))
            {
                let indices = vec![self.lower_container_top_index(path, container.ir, index)?];
                let mut prelude = Vec::new();
                let source =
                    self.nested_container_source(path, container.ir, 1, rhs, &mut prelude)?;
                prelude.push(IrStmt::Container(Box::new(IrContainerStmt::SetContainer {
                    container: container.ir,
                    indices,
                    source,
                })));
                return Ok(Some(IrStmt::Block(prelude)));
            }
            let operation = match self.model.containers[container.ir].kind {
                IrContainerKind::Associative {
                    key: IrAssocKey::String,
                } => {
                    let key = self.lower_string(path, index)?;
                    match self.model.containers[container.ir].element.clone() {
                        IrContainerElement::Packed { .. } => IrContainerStmt::SetString {
                            container: container.ir,
                            key,
                            value: self.lower_container_value(path, container.ir, rhs)?,
                        },
                        IrContainerElement::Real { .. } => IrContainerStmt::SetStringReal {
                            container: container.ir,
                            key,
                            value: self.lower_expr(path, rhs)?,
                        },
                        IrContainerElement::String => IrContainerStmt::SetStringString {
                            container: container.ir,
                            key,
                            value: self.lower_string(path, rhs)?,
                        },
                        ref element if element.is_handle() => IrContainerStmt::SetStringChandle {
                            container: container.ir,
                            key,
                            value: self.lower_container_handle(path, element, rhs)?,
                        },
                        _ => {
                            return Err(format!(
                                "string-keyed associative element write in `{path}` requires a scalar value"
                            ))
                        }
                    }
                }
                _ => {
                    let index = self.lower_container_top_index(path, container.ir, index)?;
                    match self.model.containers[container.ir].element.clone() {
                        IrContainerElement::Packed { .. } => IrContainerStmt::Set {
                            container: container.ir,
                            index,
                            value: self.lower_container_value(path, container.ir, rhs)?,
                        },
                        IrContainerElement::Real { .. } => IrContainerStmt::SetReal {
                            container: container.ir,
                            index,
                            value: self.lower_expr(path, rhs)?,
                        },
                        IrContainerElement::String => IrContainerStmt::SetStringValue {
                            container: container.ir,
                            index,
                            value: self.lower_string(path, rhs)?,
                        },
                        ref element if element.is_handle() => IrContainerStmt::SetChandleValue {
                            container: container.ir,
                            index,
                            value: self.lower_container_handle(path, element, rhs)?,
                        },
                        IrContainerElement::Container { .. } => {
                            let source = self.container_of(rhs).ok_or_else(|| {
                                format!(
                                    "nested container assignment in {path} requires a dynamic array"
                                )
                            })?;
                            if !matches!(
                                self.model.containers[source.ir].kind,
                                IrContainerKind::Dynamic
                            ) {
                                return Err(format!(
                                    "nested container assignment in {path} requires a dynamic array"
                                ));
                            }
                            IrContainerStmt::SetContainer {
                                container: container.ir,
                                indices: vec![index],
                                source: source.ir,
                            }
                        }
                        _ => {
                            return Err(format!(
                                "resizable container element write in `{path}` requires a directly represented scalar element"
                            ))
                        }
                    }
                }
            };
            return Ok(Some(IrStmt::Container(Box::new(operation))));
        }

        if let Some((dst, dst_start, count)) = self.fixed_view_slice(path, lhs)? {
            if !blocking || op != Operation::Assignment {
                return Err(format!(
                    "nonblocking or compound assignment to a fixed-array slice of native elements in `{path}` is not supported"
                ));
            }
            // The source is the whole right-hand array, or a slice of one;
            // any other source (a pattern, call or conditional) is built in
            // a temporary of the selection's own shape first.
            let mut statements = Vec::new();
            let (src, src_start) = match self.fixed_view_slice(path, rhs)? {
                Some((src, start, _)) => (src, start),
                None => match self.container_of(self.p30_unwrap_cast(rhs)) {
                    Some(src) => (src.ir, pattern_key_expr(0, 64, true, false)),
                    // Packed cells (a multidimensional class property) take
                    // the source's values directly.
                    None if self.model.containers[dst].element.is_packed() => {
                        return self
                            .lower_packed_row_write(path, lhs, rhs, dst, dst_start, count)
                            .map(Some);
                    }
                    None => {
                        let temporary = self.selection_temporary(dst, lhs, count);
                        statements.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(
                            temporary,
                        ))));
                        statements.push(self.lower_container_into(path, lhs, temporary, rhs)?);
                        (temporary, pattern_key_expr(0, 64, true, false))
                    }
                },
            };
            statements.push(IrStmt::Container(Box::new(IrContainerStmt::CopyRange {
                dst,
                dst_start,
                src,
                src_start,
                count,
            })));
            return Ok(Some(if statements.len() == 1 {
                statements.remove(0)
            } else {
                IrStmt::Block(statements)
            }));
        }
        let Some(dst) = self.container_of(lhs) else {
            return Ok(None);
        };
        if !blocking {
            return Err(format!(
                "nonblocking assignment to resizable container in `{path}` is illegal"
            ));
        }
        if op != Operation::Assignment {
            return Err(format!(
                "compound assignment to resizable container in `{path}` is not supported"
            ));
        }
        self.lower_container_into(path, lhs, dst.ir, rhs).map(Some)
    }

    /// Replace the whole of container `dst` with `rhs`. `type_node` carries
    /// the target's declared type (the assignment target, or the formal a
    /// call temporary stands for).
    pub(in super::super) fn lower_container_into(
        &mut self,
        path: &str,
        type_node: NodeId,
        dst: usize,
        rhs: NodeId,
    ) -> Result<IrStmt, String> {
        self.lower_container_into_unlocated(path, type_node, dst, rhs)
            .map_err(|error| self.locate_error(rhs, error))
    }

    /// A queue slice assigned to dynamic array `dst` (`d = q[1:2]`, and a
    /// queue nested in an element written whole, whose value travels in a
    /// dynamic temporary): an element copy (SV 7.6) through a queue
    /// temporary the slice fills. `None` for other sources.
    fn lower_queue_slice_into_dynamic(
        &mut self,
        path: &str,
        dst: usize,
        rhs: NodeId,
    ) -> Result<Option<IrStmt>, String> {
        if !matches!(self.model.containers[dst].kind, IrContainerKind::Dynamic) {
            return Ok(None);
        }
        let source = match self.kind(rhs) {
            NodeKind::Expr(ExprKind::Cast { operand, .. })
                if self.db.is_implicit_conversion(rhs) =>
            {
                *operand
            }
            _ => rhs,
        };
        if !matches!(
            self.kind(source),
            NodeKind::Expr(ExprKind::PartSelect { .. })
        ) {
            return Ok(None);
        }
        let Some(sources) = self.lower_queue_sources(path, source)? else {
            return Ok(None);
        };
        let queue = self.container_temporary_like(dst);
        self.model.containers[queue].kind = IrContainerKind::Queue {
            maximum_elements: None,
        };
        Ok(Some(IrStmt::Block(vec![
            IrStmt::Container(Box::new(IrContainerStmt::Declare(queue))),
            IrStmt::Container(Box::new(IrContainerStmt::QueueAssign {
                container: queue,
                sources,
            })),
            IrStmt::Container(Box::new(IrContainerStmt::Copy { dst, src: queue })),
        ])))
    }

    /// [`Self::lower_container_into`] before its failure is located.
    fn lower_container_into_unlocated(
        &mut self,
        path: &str,
        type_node: NodeId,
        dst: usize,
        rhs: NodeId,
    ) -> Result<IrStmt, String> {
        let dst = ContainerInfo { ir: dst };
        let rhs = self.class_array_upcast_operand(rhs).unwrap_or(rhs);
        // So does an array of interface instances, whose elements are the
        // handles of the instances.
        let rhs = match self.kind(rhs) {
            NodeKind::Expr(ExprKind::Cast { operand, .. })
                if self.interface_instance_array(*operand).is_some() =>
            {
                *operand
            }
            _ => rhs,
        };
        if let Some(statement) = self.lower_container_result_into(path, rhs, dst.ir)? {
            return Ok(statement);
        }
        // `{}` is the empty unpacked array concatenation (SV 7.10.4): every
        // element is removed, exactly as by `delete()`.
        if matches!(
            self.kind(self.p30_unwrap_cast(rhs)),
            NodeKind::Expr(ExprKind::Operation {
                op: Operation::Concat,
                operands,
                ..
            }) if operands.is_empty()
        ) && !matches!(
            self.model.containers[dst.ir].kind,
            IrContainerKind::Associative { .. }
        ) {
            return Ok(IrStmt::Container(Box::new(IrContainerStmt::Delete(dst.ir))));
        }
        // A streaming concatenation resizes a dynamic array or queue to hold
        // the whole stream, left-aligned and zero-filled (SV 11.4.14).
        if let Some(statement) = self.lower_stream_into_container(path, dst.ir, rhs)? {
            return Ok(statement);
        }
        // A dynamic array and a queue of one element type assign to each
        // other through an implicit conversion (SV 7.6), which is a whole
        // copy, not a bit-stream cast. An explicit cast between different
        // element widths is a bit-stream cast instead.
        if let Some(source) = self
            .container_of(self.p30_unwrap_cast(rhs))
            .filter(|source| source.ir != dst.ir)
        {
            let (target, origin) = (
                &self.model.containers[dst.ir],
                &self.model.containers[source.ir],
            );
            // A fixed-array view takes a dynamic array or queue of its
            // element type only of its own size (SV 7.6), never resized.
            if self.is_fixed_view(dst.ir)
                && !self.is_fixed_view(source.ir)
                && matches!(
                    origin.kind,
                    IrContainerKind::Dynamic | IrContainerKind::Queue { .. }
                )
                && target.element.copies_from(&origin.element)
                && target.element.packed().map(|(width, _, _)| width)
                    == origin.element.packed().map(|(width, _, _)| width)
            {
                if let Some(count) = target
                    .initial_size
                    .and_then(|count| u32::try_from(count).ok())
                {
                    let copy = IrStmt::Container(Box::new(IrContainerStmt::Copy {
                        dst: dst.ir,
                        src: source.ir,
                    }));
                    return Ok(self.fixed_size_checked(
                        path,
                        type_node,
                        source.ir,
                        count,
                        vec![copy],
                    ));
                }
            }
            if matches!(
                (&target.kind, &origin.kind),
                (IrContainerKind::Dynamic, IrContainerKind::Queue { .. })
                    | (IrContainerKind::Queue { .. }, IrContainerKind::Dynamic)
            ) && target.element.compatible_with(&origin.element)
                && target.element.is_packed() == origin.element.is_packed()
                && target.element.packed().map(|(width, _, _)| width)
                    == origin.element.packed().map(|(width, _, _)| width)
            {
                return Ok(IrStmt::Container(Box::new(IrContainerStmt::Copy {
                    dst: dst.ir,
                    src: source.ir,
                })));
            }
        }
        // A row or slice converted implicitly (`d = o.g[i]`) is an element
        // copy, not a bit-stream cast.
        if matches!(self.kind(rhs), NodeKind::Expr(ExprKind::Cast { .. }))
            && self.db.is_implicit_conversion(rhs)
            && self.is_fixed_view_slice(rhs)
        {
            if let Some((src, start, count)) = self.fixed_view_slice(path, rhs)? {
                return self.lower_slice_into(path, dst.ir, src, start, count);
            }
        }
        // A whole fixed array of strings, handles or records converted
        // implicitly to a dynamic array (`d = t`, SV 7.6) is an element copy
        // too; a bit-stream cast needs packed elements.
        if matches!(self.kind(rhs), NodeKind::Expr(ExprKind::Cast { .. }))
            && self.db.is_implicit_conversion(rhs)
            && !self.model.containers[dst.ir].element.is_packed()
        {
            let whole = self
                .container_of(self.p30_unwrap_cast(rhs))
                .map(|source| source.ir)
                .filter(|source| *source != dst.ir && self.is_fixed_view(*source))
                .and_then(|source| {
                    let origin = &self.model.containers[source];
                    let target = &self.model.containers[dst.ir];
                    (target.element.compatible_with(&origin.element))
                        .then_some(origin.initial_size)
                        .flatten()
                        .map(|count| (source, count))
                });
            if let Some((source, count)) = whole {
                return self.lower_slice_into(
                    path,
                    dst.ir,
                    source,
                    pattern_key_expr(0, 64, true, false),
                    count,
                );
            }
        }
        if let Some(statement) = self.lower_queue_slice_into_dynamic(path, dst.ir, rhs)? {
            return Ok(statement);
        }
        // A member array a native value holds in its own slot (SV 7.6).
        if let Some(statement) = self.native_slot_into_container(path, dst.ir, rhs)? {
            return Ok(statement);
        }
        // A whole fixed array of integral records or reals (SV 7.6).
        if let Some(statement) = self.fixed_array_into_container(path, dst.ir, rhs)? {
            return Ok(statement);
        }
        if let Some(statement) = self.lower_bitstream_cast_container_assignment(path, rhs, &dst)? {
            return Ok(statement);
        }
        let descriptor = self.query_descriptor(type_node).cloned();
        if self.assignment_pattern_operands(path, rhs)?.is_some() {
            return self.lower_container_pattern(path, dst.ir, rhs, descriptor.as_ref());
        }
        if let Some(statement) = self.nested_pop_into(dst.ir, rhs) {
            return Ok(statement);
        }
        if let Some(statement) = self.container_method_result(path, dst.ir, rhs)? {
            return Ok(statement);
        }
        let new_array = match self.kind(rhs) {
            NodeKind::Expr(ExprKind::NewArray { size, initializer }) => Some((*size, *initializer)),
            _ => None,
        };
        if let Some((size, initializer)) = new_array {
            if !matches!(self.model.containers[dst.ir].kind, IrContainerKind::Dynamic) {
                return Err(format!("new[] target in `{path}` is not a dynamic array"));
            }
            // The size takes the 64 signed bits of a longint (SV 7.5.1) but
            // stays four-state: the runtime size check reports X or Z bits
            // where a two-state conversion would size the array from 0s
            // (S07-D17).
            let mut size = ir_to_storage(self.lower_expr(path, size)?, 64, true, false)?;
            let mut statements = Vec::new();
            let initializer = match initializer {
                Some(node) => match self.container_of(node).filter(|source| {
                    matches!(
                        self.model.containers[source.ir].kind,
                        IrContainerKind::Dynamic
                    )
                }) {
                    Some(source) => Some(source.ir),
                    // Any array assignment-compatible with the target (SV
                    // 7.5.1) is copied into a temporary first, after the
                    // size is evaluated.
                    None => {
                        let name = format!("_llg_new_size_{}", node.0);
                        statements.push(IrStmt::DeclLocal {
                            name: name.clone(),
                            width: size.width,
                            signed: size.signed,
                            two_state: false,
                            init: Some(Box::new(size.clone())),
                        });
                        size =
                            IrExpr::new(IrExprKind::LocalRead(name), size.width, size.signed, None);
                        let temporary = self.container_temporary_like(dst.ir);
                        statements.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(
                            temporary,
                        ))));
                        statements.push(self.lower_container_into(path, node, temporary, node)?);
                        Some(temporary)
                    }
                },
                None => None,
            };
            statements.push(IrStmt::Container(Box::new(IrContainerStmt::DynamicNew {
                container: dst.ir,
                size,
                initializer,
            })));
            return Ok(match statements.len() {
                1 => statements.remove(0),
                _ => IrStmt::Block(statements),
            });
        }
        if let Some((src, start, count)) = self.fixed_view_slice(path, rhs)? {
            return self.lower_slice_into(path, dst.ir, src, start, count);
        }
        // A known predicate assigns one alternative; an ambiguous one
        // evaluates both into temporaries and merges them leaf by leaf
        // (SV 11.4.11, see [`IrContainerStmt::Merge`]).
        let source = self.p30_unwrap_cast(rhs);
        if self.is_conditional(source) {
            let mut sink = ContainerConditional {
                type_node,
                dst: dst.ir,
            };
            return self.expand_conditional(path, &mut sink, source);
        }
        if matches!(
            self.model.containers[dst.ir].kind,
            IrContainerKind::Queue { .. }
        ) {
            if let Some(sources) = self.lower_queue_sources(path, rhs)? {
                return Ok(IrStmt::Container(Box::new(IrContainerStmt::QueueAssign {
                    container: dst.ir,
                    sources,
                })));
            }
        }
        if let Some(statement) = self.lower_container_concat_into(path, dst.ir, rhs)? {
            return Ok(statement);
        }
        let Some(src) = self.container_of(rhs) else {
            // A whole class property of integral cells (`h.g = r2`) takes
            // a fixed-array value cell for cell, as one of its rows does.
            if self.is_fixed_view(dst.ir) && self.model.containers[dst.ir].element.is_packed() {
                if let Some(count) = self.model.containers[dst.ir].initial_size {
                    return self.lower_packed_row_write(
                        path,
                        type_node,
                        rhs,
                        dst.ir,
                        pattern_key_expr(0, 64, true, false),
                        count,
                    );
                }
            }
            // A whole real class property takes a real array value element
            // for element, every value read before the first write.
            if self.is_fixed_view(dst.ir) && self.model.containers[dst.ir].element.is_real() {
                if let Some((dims, _)) = self.real_array_shape(type_node) {
                    let values = self.real_array_values(path, rhs, &dims)?;
                    let mut statements = Vec::with_capacity(values.len() * 2);
                    let mut writes = Vec::with_capacity(values.len());
                    for (position, value) in values.into_iter().enumerate() {
                        let name = format!("_llg_real_view_{}_{position}", rhs.0);
                        statements.push(IrStmt::DeclLocal {
                            name: name.clone(),
                            width: 0,
                            signed: false,
                            two_state: false,
                            init: Some(Box::new(value)),
                        });
                        writes.push(IrStmt::Container(Box::new(IrContainerStmt::SetReal {
                            container: dst.ir,
                            index: pattern_key_expr(
                                i128::try_from(position).unwrap_or(i128::MAX),
                                64,
                                true,
                                false,
                            ),
                            value: IrExpr::new(IrExprKind::LocalRead(name), 0, false, None),
                        })));
                    }
                    statements.extend(writes);
                    return Ok(IrStmt::Block(statements));
                }
            }
            if let Some(statement) = self.view_from_element(path, dst.ir, rhs)? {
                return Ok(statement);
            }
            self.reject_native_row_copy(path, rhs)?;
            if let Some(error) = self.record_result_member_error(rhs, path) {
                return Err(error);
            }
            return Err(format!(
                "resizable container assignment in `{path}` from `{}` is not supported",
                self.message_text(rhs, "this source")
            ));
        };
        Ok(IrStmt::Container(Box::new(IrContainerStmt::Copy {
            dst: dst.ir,
            src: src.ir,
        })))
    }

    /// Replace container `dst` with a slice of a fixed-array view. A
    /// dynamic-array destination takes the slice size first; the runtime
    /// snapshots the source before writing.
    /// An activation container shaped like the selection `node` of view
    /// `view` (`count` cells): the view's own shape when `node` is the whole
    /// view, its declared row dimensions when `node` is a row of a
    /// multidimensional view, else one dimension from 0.
    pub(in super::super) fn selection_temporary(
        &mut self,
        view: usize,
        node: NodeId,
        count: u64,
    ) -> usize {
        let temporary = self.container_temporary_like(view);
        if self
            .container_of(self.p30_unwrap_cast(node))
            .is_some_and(|whole| whole.ir == view)
        {
            return temporary;
        }
        self.model.containers[temporary].initial_size = Some(count);
        self.fixed_view_ranges.remove(&temporary);
        self.fixed_view_dims.remove(&temporary);
        let rows = match self.kind(self.p30_unwrap_cast(node)) {
            NodeKind::Expr(ExprKind::ArraySelect { indices, .. }) => self
                .fixed_view_dims
                .get(&view)
                .filter(|dimensions| indices.len() < dimensions.len())
                .map(|dimensions| dimensions[indices.len()..].to_vec()),
            _ => None,
        };
        match rows {
            Some(rows) if rows.len() > 1 => {
                self.fixed_view_dims.insert(temporary, rows);
            }
            Some(rows) => {
                self.fixed_view_ranges.insert(temporary, rows[0]);
            }
            None => {
                let last = i32::try_from(count.saturating_sub(1)).unwrap_or(i32::MAX);
                self.fixed_view_ranges.insert(temporary, (0, last));
            }
        }
        temporary
    }

    pub(super) fn lower_slice_into(
        &mut self,
        path: &str,
        dst: usize,
        src: usize,
        start: IrExpr,
        count: u64,
    ) -> Result<IrStmt, String> {
        // Packed cells copy only between packed arrays (a row of a
        // multidimensional class property, SIM-011).
        if !matches!(self.model.containers[dst].kind, IrContainerKind::Dynamic)
            || self.model.containers[dst].element.is_packed()
                != self.model.containers[src].element.is_packed()
        {
            return Err(format!(
                "fixed-array slice in `{path}` can only be assigned to a fixed or dynamic array"
            ));
        }
        let mut statements = Vec::new();
        if self.model.containers[dst].initial_size != Some(count) {
            let temporary = self.container_temporary_like(dst);
            self.model.containers[temporary].initial_size = Some(count);
            statements.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(
                temporary,
            ))));
            statements.push(IrStmt::Container(Box::new(IrContainerStmt::CopyRange {
                dst: temporary,
                dst_start: pattern_key_expr(0, 64, true, false),
                src,
                src_start: start,
                count,
            })));
            statements.push(IrStmt::Container(Box::new(IrContainerStmt::Copy {
                dst,
                src: temporary,
            })));
            return Ok(IrStmt::Block(statements));
        }
        Ok(IrStmt::Container(Box::new(IrContainerStmt::CopyRange {
            dst,
            dst_start: pattern_key_expr(0, 64, true, false),
            src,
            src_start: start,
            count,
        })))
    }

    /// `dst = q.pop_front()` over a queue of containers: the end element is
    /// read into `dst` and then removed, so an empty queue leaves `dst` empty
    /// (SV 7.10.2.4) and reports the removal. `None` for other sources.
    /// The position `pop_back` (`back`) or `pop_front` removes from `queue`.
    fn queue_pop_position(queue: usize, back: bool) -> IrExpr {
        if !back {
            return pattern_key_expr(0, 32, true, true);
        }
        crate::sim::codegen::lowering::common_bin_expr(
            IrBinOp::Sub,
            Self::queue_size(queue),
            pattern_key_expr(1, 32, true, true),
        )
    }

    fn queue_size(queue: usize) -> IrExpr {
        IrExpr::new(
            IrExprKind::Container(Box::new(IrContainerExpr::Size(queue))),
            32,
            true,
            None,
        )
    }

    /// The removal of the element `pop_back` (`back`) or `pop_front` takes
    /// from `queue`: an empty queue is left as it is, without a warning, as
    /// a pop of one returns its default (SV 7.10.2.4-5).
    pub(in super::super) fn queue_pop_removal(queue: usize, back: bool) -> IrStmt {
        IrStmt::If {
            cond: IrExpr::new(
                IrExprKind::Bin {
                    op: IrBinOp::Neq,
                    a: Box::new(Self::queue_size(queue)),
                    b: Box::new(pattern_key_expr(0, 32, true, true)),
                },
                1,
                false,
                None,
            ),
            then_: vec![IrStmt::Container(Box::new(IrContainerStmt::DeleteIndex {
                container: queue,
                index: Self::queue_pop_position(queue, back),
            }))],
            els: None,
            check: crate::sim::ir::IrUniquePriorityCheck::None,
        }
    }

    fn nested_pop_into(&mut self, dst: usize, rhs: NodeId) -> Option<IrStmt> {
        let NodeKind::MethodCall {
            name,
            receiver: Some(receiver),
            ..
        } = self.kind(rhs)
        else {
            return None;
        };
        let back = match name.as_str() {
            "pop_front" => false,
            "pop_back" => true,
            _ => return None,
        };
        let queue = self.container_of(*receiver)?.ir;
        let nested = self.container_element_type(queue, 1)?;
        let (IrContainerElement::Container { element, .. }, Some(kind)) =
            (nested.clone(), nested.nested_kind())
        else {
            return None;
        };
        let index = Self::queue_pop_position(queue, back);
        let root = |write: bool| {
            crate::sim::ir::IrValueItemRoot::Element(IrChandleExpr::ContainerElement {
                container: queue,
                indices: vec![index.clone()],
                key: None,
                write,
            })
        };
        let alias = self.model.containers.len();
        self.model.containers.push(IrContainer {
            c_name: format!("S_llg_container_{alias}"),
            element: *element,
            kind,
            initial_size: None,
            activation: true,
            class_field: None,
            receiver: None,
        });
        let mut statements = vec![
            IrStmt::Container(Box::new(IrContainerStmt::BindElement {
                root: root(false),
                items: Vec::new(),
                container: alias,
                live: false,
            })),
            IrStmt::Container(Box::new(IrContainerStmt::Copy { dst, src: alias })),
        ];
        statements.push(Self::queue_pop_removal(queue, back));
        Some(IrStmt::Block(statements))
    }

    /// Read-modify-write of one packed or real element of a resizable
    /// container, selected by a single index or by an index path through
    /// nested levels at any depth (`c[i] op= v`, `c[k][i][j]++`). Every index
    /// is evaluated once for the read and once for the write, so each must be
    /// free of side effects. A nonexistent associative entry reads its
    /// default (SV 7.8.6); the write then creates it, and appends at a queue
    /// level's size, as a plain nested write does.
    pub(in super::super) fn lower_container_element_update(
        &mut self,
        path: &str,
        lhs: NodeId,
        update: &mut dyn FnMut(&str, IrExpr) -> Result<IrExpr, String>,
    ) -> Result<IrStmt, String> {
        let mut statements = Vec::new();
        self.container_element_rmw(
            path,
            lhs,
            &mut |_, path, current| update(path, current),
            None,
            &mut statements,
        )?;
        Ok(if statements.len() == 1 {
            statements.remove(0)
        } else {
            IrStmt::Block(statements)
        })
    }

    /// `x = c[i][j]++`, `x = (c[k] += v)`: the update of a resizable
    /// container's packed or real element as an expression, yielding the old
    /// value when `post` and else the new one (SV 11.4.1, 11.4.2). A fixed
    /// view has an lvalue of its own and takes no such form.
    pub(in super::super) fn container_element_mutation(
        &mut self,
        path: &str,
        lhs: NodeId,
        post: bool,
        update: &mut dyn FnMut(&mut Self, &str, IrExpr) -> Result<IrExpr, String>,
    ) -> Result<Option<IrExpr>, String> {
        let resizable = self
            .element_select(lhs)
            .is_some_and(|(container, _)| !self.is_fixed_view(container.ir));
        if !resizable && self.nested_scalar_element(lhs).is_none() {
            return Ok(None);
        }
        let mut statements = Vec::new();
        let sequence = self.native_copy_sequence;
        self.native_copy_sequence += 2;
        let (old, new) =
            self.container_element_rmw(path, lhs, update, Some(sequence), &mut statements)?;
        let value = if post { old } else { new };
        let (width, signed) = (value.width, value.signed);
        Ok(Some(IrExpr::new(
            IrExprKind::Sequence(Box::new(crate::sim::ir::IrSequenceExpr {
                statements,
                value,
            })),
            width,
            signed,
            None,
        )))
    }

    /// Read the element `lhs` selects, store the value `update` computes
    /// from it and return the old and the new value. With `capture`, both
    /// are kept in locals named from that sequence number, so the returned
    /// expressions read no storage again.
    fn container_element_rmw(
        &mut self,
        path: &str,
        lhs: NodeId,
        update: &mut dyn FnMut(&mut Self, &str, IrExpr) -> Result<IrExpr, String>,
        capture: Option<usize>,
        statements: &mut Vec<IrStmt>,
    ) -> Result<(IrExpr, IrExpr), String> {
        let single = self
            .element_select(lhs)
            .map(|(container, index)| (container.ir, vec![index]));
        let (container, source_indices) = single
            .or_else(|| self.nested_scalar_element(lhs))
            .ok_or_else(|| {
                format!("read-modify-write of a nested resizable container element in `{path}` is not supported")
            })?;
        if !source_indices
            .iter()
            .all(|index| self.side_effect_free(*index))
        {
            return Err(format!(
                "read-modify-write of a resizable container element in `{path}` requires an index without side effects"
            ));
        }
        let element = self
            .container_element_type(container, source_indices.len())
            .ok_or_else(|| format!("invalid nested container write in {path}"))?;
        let keep = |value: IrExpr, name: Option<String>, statements: &mut Vec<IrStmt>| {
            let Some(name) = name else {
                return value;
            };
            let (width, signed) = (value.width, value.signed);
            statements.push(IrStmt::DeclLocal {
                name: name.clone(),
                width,
                signed,
                two_state: false,
                init: Some(Box::new(value)),
            });
            IrExpr::new(IrExprKind::LocalRead(name), width, signed, None)
        };
        let current = self.lower_expr(path, lhs)?;
        let old = keep(
            current,
            capture.map(|sequence| format!("_llg_element_update_{sequence}")),
            statements,
        );
        let value = update(self, path, old.clone())?;
        let value = self.element_update_value(path, &element, value)?;
        let new = keep(
            value,
            capture.map(|sequence| format!("_llg_element_update_{}", sequence + 1)),
            statements,
        );
        let value = new.clone();
        let real = element.is_real();
        let operation = match (
            source_indices.as_slice(),
            &self.model.containers[container].kind,
        ) {
            (
                [index],
                IrContainerKind::Associative {
                    key: IrAssocKey::String,
                },
            ) => {
                let key = self.lower_string(path, *index)?;
                if real {
                    IrContainerStmt::SetStringReal {
                        container,
                        key,
                        value,
                    }
                } else {
                    IrContainerStmt::SetString {
                        container,
                        key,
                        value,
                    }
                }
            }
            ([index], _) => {
                let index = self.lower_container_top_index(path, container, *index)?;
                if real {
                    IrContainerStmt::SetReal {
                        container,
                        index,
                        value,
                    }
                } else {
                    IrContainerStmt::Set {
                        container,
                        index,
                        value,
                    }
                }
            }
            _ => {
                let indices = self.lower_container_path_indices(path, container, source_indices)?;
                if real {
                    IrContainerStmt::SetNestedReal {
                        container,
                        indices,
                        value,
                    }
                } else {
                    IrContainerStmt::SetNested {
                        container,
                        indices,
                        value,
                    }
                }
            }
        };
        statements.push(IrStmt::Container(Box::new(operation)));
        Ok((old, new))
    }

    /// `sa[k][i] = c`: a byte write into a string element of a resizable
    /// container or a string leaf selected at run time. A copy of the string
    /// takes the byte as a string variable does (SV 6.16: an index out of
    /// range or a zero byte changes nothing) and is written back. A container
    /// element write creates a missing entry and appends at a queue level's
    /// size as any element write does; its indices are evaluated for the read
    /// and again for the write.
    fn lower_container_string_byte_write(
        &mut self,
        path: &str,
        element: NodeId,
        byte: NodeId,
        rhs: NodeId,
        blocking: bool,
        op: Operation,
    ) -> Result<IrStmt, String> {
        if !blocking {
            return Err(format!(
                "nonblocking assignment to resizable container element in `{path}` is illegal"
            ));
        }
        if op != Operation::Assignment {
            return Err(format!(
                "compound assignment to a byte of a string container element in `{path}` is not supported"
            ));
        }
        if let Some(select) = self.native_member_select(path, element)? {
            let position = self.object_index_argument(path, byte)?;
            let value = self.object_int_argument(path, rhs, 8)?;
            return self.native_member_select_string_byte(path, &select, position, value);
        }
        if !self.side_effect_free(element) {
            return Err(format!(
                "a byte write into a string container element in `{path}` requires indices without side effects"
            ));
        }
        let name = format!("_llg_string_byte_{}", self.native_copy_sequence);
        self.native_copy_sequence += 1;
        let position = self.object_index_argument(path, byte)?;
        let value = self.object_int_argument(path, rhs, 8)?;
        let current = self.lower_string(path, element)?;
        let store =
            self.container_string_store(path, element, IrStringExpr::LocalRead(name.clone()))?;
        Ok(IrStmt::Block(vec![
            IrStmt::DeclString {
                name: name.clone(),
                init: Some(current),
            },
            IrStmt::Object(Box::new(crate::sim::ir::IrObjectStmt::StringPutcLocal(
                name, position, value,
            ))),
            store,
        ]))
    }

    /// The stored form of the updated value of a packed or real element.
    fn element_update_value(
        &self,
        path: &str,
        element: &IrContainerElement,
        value: IrExpr,
    ) -> Result<IrExpr, String> {
        if element.is_real() {
            if value.is_real() {
                return Ok(value);
            }
            return Ok(IrExpr::new(
                IrExprKind::CastToReal {
                    a: Box::new(value),
                    shortreal: matches!(element, IrContainerElement::Real { shortreal: true }),
                },
                0,
                true,
                None,
            ));
        }
        let Some((width, signed, two_state)) = element.packed() else {
            return Err(format!(
                "read-modify-write of a resizable container element in `{path}` requires a packed or real element"
            ));
        };
        ir_to_storage(
            apply_assignment_expression_width(value, width),
            width,
            signed,
            two_state,
        )
    }

    /// The container and index path of `node` when it selects one packed or
    /// real element below a nested container level.
    pub(in super::super) fn nested_scalar_element(
        &self,
        node: NodeId,
    ) -> Option<(usize, Vec<NodeId>)> {
        let (container, indices) = self.container_element_path(node)?;
        let element = self.container_element_type(container, indices.len())?;
        (indices.len() > 1 && (element.is_real() || element.packed().is_some()))
            .then_some((container, indices))
    }

    /// Whether `node` selects one element of a resizable container with a
    /// single index.
    pub(in super::super) fn is_container_element(&self, node: NodeId) -> bool {
        self.element_select(node).is_some()
    }

    /// Whether evaluating `node` twice is indistinguishable from evaluating
    /// it once: no calls, assignments or increments anywhere inside it.
    pub(in super::super) fn side_effect_free(&self, node: NodeId) -> bool {
        match self.kind(node) {
            NodeKind::FuncCall { .. } | NodeKind::MethodCall { .. } | NodeKind::SysCall { .. } => {
                return false
            }
            NodeKind::Expr(ExprKind::Operation {
                op:
                    Operation::Assignment
                    | Operation::PostIncrement
                    | Operation::PreIncrement
                    | Operation::PostDecrement
                    | Operation::PreDecrement,
                ..
            }) => return false,
            _ => {}
        }
        self.node(node)
            .children
            .iter()
            .all(|child| self.side_effect_free(*child))
    }
}
