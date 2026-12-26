//! Queries.

use super::*;

impl<'a> Codegen<'a> {
    pub(in super::super) fn is_container_string_expr(&self, node: NodeId) -> bool {
        if let Some((container, _)) = self.queue_pop_call(node) {
            return self.model.containers[container].element.is_string();
        }
        if let Some((container, _)) = self.associative_string_element(node) {
            return self.model.containers[container].element.is_string();
        }
        self.container_element_path(node)
            .and_then(|(container, indices)| self.container_element_type(container, indices.len()))
            .is_some_and(|element| element.is_string())
    }

    pub(in super::super) fn lower_container_string_query(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrStringExpr>, String> {
        if let Some((container, back)) = self.queue_pop_call(node) {
            if self.model.containers[container].element.is_string() {
                return Ok(Some(IrStringExpr::QueuePop { container, back }));
            }
        }
        if let Some((container, key)) = self.associative_string_element(node) {
            if self.model.containers[container].element.is_string() {
                return Ok(Some(IrStringExpr::AssociativeGet {
                    container,
                    key: Box::new(self.lower_string(path, key)?),
                }));
            }
        }
        let Some((container, indices)) = self.container_element_path(node) else {
            return Ok(None);
        };
        if !self
            .container_element_type(container, indices.len())
            .is_some_and(|element| element.is_string())
        {
            return Ok(None);
        }
        let indices = self.lower_container_path_indices(path, container, indices)?;
        Ok(Some(if indices.len() == 1 {
            IrStringExpr::ContainerGet {
                container,
                index: Box::new(indices.into_iter().next().unwrap()),
            }
        } else {
            IrStringExpr::ContainerGetNested { container, indices }
        }))
    }

    /// `sa[k][i]` of `string sa[$]` (or of a fixed array of strings, or of a
    /// string member array): the frontend flattens a byte select of a string
    /// element into the element's select and keeps the select of the element
    /// itself as a child. Returns that element and the byte index.
    pub(in super::super) fn container_string_byte(&self, node: NodeId) -> Option<(NodeId, NodeId)> {
        let NodeKind::Expr(ExprKind::ArraySelect { indices, .. }) = self.kind(node) else {
            return None;
        };
        let (&byte, prefix) = indices.split_last()?;
        if prefix.is_empty() {
            return None;
        }
        let element = self.node(node).children.iter().copied().find(|child| {
            matches!(
                self.kind(*child),
                NodeKind::Expr(ExprKind::ArraySelect { indices, .. }) if indices.as_slice() == prefix
            )
        })?;
        self.query_descriptor(element)
            .is_some_and(|descriptor| descriptor.shape == TypeShape::String)
            .then_some((element, byte))
    }

    /// Store `value` in the string element of a resizable container that
    /// `node` selects.
    pub(in super::super) fn container_string_store(
        &mut self,
        path: &str,
        node: NodeId,
        value: IrStringExpr,
    ) -> Result<IrStmt, String> {
        let operation = if let Some((container, key)) = self.associative_string_element(node) {
            IrContainerStmt::SetStringString {
                container,
                key: self.lower_string(path, key)?,
                value,
            }
        } else if let Some((container, index)) = self.element_select(node) {
            IrContainerStmt::SetStringValue {
                container: container.ir,
                index: self.lower_container_top_index(path, container.ir, index)?,
                value,
            }
        } else {
            let (container, indices) = self.container_element_path(node).ok_or_else(|| {
                format!("string element write in `{path}` has no container element path")
            })?;
            IrContainerStmt::SetNestedString {
                container,
                indices: self.lower_container_path_indices(path, container, indices)?,
                value,
            }
        };
        Ok(IrStmt::Container(Box::new(operation)))
    }

    /// The storage position of the cell that one index per dimension
    /// selects in a multidimensional fixed view, which keeps its cells in
    /// one row-major level; `None` for any other container or selection.
    pub(in super::super) fn view_cell_position(
        &mut self,
        path: &str,
        container: usize,
        indices: &[NodeId],
    ) -> Result<Option<IrExpr>, String> {
        let Some(dimensions) = self.fixed_view_dims.get(&container).cloned() else {
            return Ok(None);
        };
        if dimensions.len() != indices.len() {
            return Ok(None);
        }
        self.lower_view_position(path, &dimensions, indices)
            .map(Some)
    }

    /// The identity stored in one element of a resizable event container.
    /// A missing or invalid element yields null (SV Table 7-1), which the
    /// runtime treats as the null event handle.
    pub(in super::super) fn container_event_handle(
        &mut self,
        scope_path: &str,
        container: usize,
        indices: &[NodeId],
    ) -> Result<IrChandleExpr, String> {
        let name = self.model.containers[container].c_name.clone();
        let Some(&first) = indices.first() else {
            return Err(format!(
                "event container `{name}` in `{scope_path}` must be selected to one element"
            ));
        };
        let events = self.model.containers[container].element.is_event();
        if let Some(index) = events
            .then(|| self.view_cell_position(scope_path, container, indices))
            .transpose()?
            .flatten()
        {
            return Ok(IrChandleExpr::ContainerGet {
                container,
                index: Box::new(index),
            });
        }
        if !self
            .container_element_type(container, indices.len())
            .is_some_and(|element| element.is_event())
        {
            return Err(format!(
                "event container select of `{name}` in `{scope_path}` does not name one event element"
            ));
        }
        if matches!(
            self.model.containers[container].kind,
            IrContainerKind::Associative {
                key: IrAssocKey::String
            }
        ) {
            if indices.len() != 1 {
                return Err(format!(
                    "nested string-keyed event container `{name}` in `{scope_path}` is not supported"
                ));
            }
            return Ok(IrChandleExpr::AssociativeGet {
                container,
                key: Box::new(self.lower_string(scope_path, first)?),
            });
        }
        let mut indices =
            self.lower_container_path_indices(scope_path, container, indices.to_vec())?;
        Ok(if indices.len() == 1 {
            IrChandleExpr::ContainerGet {
                container,
                index: Box::new(indices.remove(0)),
            }
        } else {
            IrChandleExpr::ContainerGetNested { container, indices }
        })
    }

    /// A `pop_front()`/`pop_back()` call on a queue: its container and
    /// whether it removes the back element.
    pub(in super::super) fn queue_pop_call(&self, node: NodeId) -> Option<(usize, bool)> {
        let NodeKind::MethodCall {
            name,
            receiver: Some(receiver),
            ..
        } = self.kind(node)
        else {
            return None;
        };
        let back = match name.as_str() {
            "pop_front" => false,
            "pop_back" => true,
            _ => return None,
        };
        let container = self.container_of(*receiver)?.ir;
        matches!(
            self.model.containers[container].kind,
            IrContainerKind::Queue { .. }
        )
        .then_some((container, back))
    }

    /// Lower the value stored into a handle element. Event elements store
    /// the synchronization object of an event handle (or null); object and
    /// chandle elements store the handle itself. Neither copies the referent.
    pub(super) fn lower_container_handle(
        &mut self,
        path: &str,
        element: &IrContainerElement,
        value: NodeId,
    ) -> Result<IrChandleExpr, String> {
        if element.is_process() {
            return Ok(IrChandleExpr::Process(Box::new(
                self.lower_process(path, value)?,
            )));
        }
        if !element.is_event() {
            // A mailbox constructor needs the element type of the mailbox
            // specialization, which only the mailbox lowering resolves.
            if matches!(self.kind(value), NodeKind::Expr(ExprKind::NewClass { .. }))
                && self.is_mailbox_expr(path, value)
            {
                let element = self.mailbox_element_for_decl(value);
                return Ok(IrChandleExpr::Mailbox(Box::new(
                    self.lower_mailbox_expr(path, value, element)?,
                )));
            }
            return self.lower_chandle(path, value);
        }
        if self.is_null_event_expression(value) {
            return Ok(IrChandleExpr::Null);
        }
        if let Some((container, back)) = self
            .queue_pop_call(value)
            .filter(|(container, _)| self.model.containers[*container].element.is_event())
        {
            return Ok(IrChandleExpr::QueuePop { container, back });
        }
        let Some(target) = self.event_target_of(value) else {
            return Err(format!(
                "event container element in `{path}` requires an event handle or null"
            ));
        };
        let event = self.event_ref_of(&target, path)?;
        Ok(IrChandleExpr::EventObject(Box::new(event)))
    }

    /// Whether `node` reads or pops a `process` element of container
    /// storage (lowered through `lower_process`, never as a chandle).
    pub(in super::super) fn is_container_process_expr(&self, node: NodeId) -> bool {
        if let Some((container, _)) = self.queue_pop_call(node) {
            return self.model.containers[container].element.is_process();
        }
        if let Some((container, _)) = self.associative_string_element(node) {
            return self.model.containers[container].element.is_process();
        }
        self.container_element_path(node)
            .and_then(|(container, indices)| self.container_element_type(container, indices.len()))
            .is_some_and(|element| element.is_process())
    }

    /// The element handle read by a process container access, wrapped by
    /// the caller as `IrProcessExpr::Handle`.
    pub(in super::super) fn lower_container_process_query(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrChandleExpr>, String> {
        if !self.is_container_process_expr(node) {
            return Ok(None);
        }
        if let Some((container, back)) = self.queue_pop_call(node) {
            return Ok(Some(IrChandleExpr::QueuePop { container, back }));
        }
        if let Some((container, key)) = self.associative_string_element(node) {
            return Ok(Some(IrChandleExpr::AssociativeGet {
                container,
                key: Box::new(self.lower_string(path, key)?),
            }));
        }
        let Some((container, indices)) = self.container_element_path(node) else {
            return Ok(None);
        };
        let mut indices = self.lower_container_path_indices(path, container, indices)?;
        Ok(Some(if indices.len() == 1 {
            IrChandleExpr::ContainerGet {
                container,
                index: Box::new(indices.remove(0)),
            }
        } else {
            IrChandleExpr::ContainerGetNested { container, indices }
        }))
    }

    pub(in super::super) fn is_container_chandle_expr(&self, node: NodeId) -> bool {
        if let Some((container, _)) = self.queue_pop_call(node) {
            return self.model.containers[container].element.is_object_handle();
        }
        if let Some((container, _)) = self.associative_string_element(node) {
            return self.model.containers[container].element.is_object_handle();
        }
        self.container_element_path(node)
            .and_then(|(container, indices)| self.container_element_type(container, indices.len()))
            .is_some_and(|element| element.is_object_handle())
    }

    pub(in super::super) fn lower_container_chandle_query(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrChandleExpr>, String> {
        if let Some((container, back)) = self.queue_pop_call(node) {
            if self.model.containers[container].element.is_object_handle() {
                return Ok(Some(IrChandleExpr::QueuePop { container, back }));
            }
        }
        if let Some((container, key)) = self.associative_string_element(node) {
            if self.model.containers[container].element.is_object_handle() {
                return Ok(Some(IrChandleExpr::AssociativeGet {
                    container,
                    key: Box::new(self.lower_string(path, key)?),
                }));
            }
        }
        let Some((container, indices)) = self.container_element_path(node) else {
            return Ok(None);
        };
        if !self
            .container_element_type(container, indices.len())
            .is_some_and(|element| element.is_object_handle())
        {
            return Ok(None);
        }
        let indices = self.lower_container_path_indices(path, container, indices)?;
        Ok(Some(if indices.len() == 1 {
            IrChandleExpr::ContainerGet {
                container,
                index: Box::new(indices.into_iter().next().unwrap()),
            }
        } else {
            IrChandleExpr::ContainerGetNested { container, indices }
        }))
    }

    pub(in super::super) fn lower_container_query(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrExpr>, String> {
        if let Some(value) = self.lower_container_flattened_select(path, node)? {
            return Ok(Some(value));
        }
        // `item` of a generated loop over a string-keyed array.
        if let Some((container, iterator, true)) = self.inline_element_path(node) {
            let element = self.model.containers[container].element.clone();
            let key = self.lower_string(path, iterator)?;
            let (operation, width, signed) = if element.is_real() {
                (IrContainerExpr::GetStringReal { container, key }, 0, false)
            } else if element.is_packed() {
                (
                    IrContainerExpr::GetString { container, key },
                    element.width(),
                    element.signed(),
                )
            } else {
                return Ok(None);
            };
            return Ok(Some(IrExpr::new(
                IrExprKind::Container(Box::new(operation)),
                width,
                signed,
                None,
            )));
        }
        if let Some((container, indices)) = self.container_element_path(node) {
            let element = self
                .container_element_type(container, indices.len())
                .ok_or_else(|| {
                    format!("nested container access in {path} crosses a non-container element")
                })?;
            if element.is_string() || element.is_handle() {
                return Ok(None);
            }
            let indices = self.lower_container_path_indices(path, container, indices)?;
            let operation = if indices.len() == 1 {
                if element.is_real() {
                    IrContainerExpr::GetReal {
                        container,
                        index: Box::new(indices.into_iter().next().unwrap()),
                    }
                } else if element.is_packed() {
                    IrContainerExpr::Get {
                        container,
                        index: Box::new(indices.into_iter().next().unwrap()),
                    }
                } else {
                    // A record element of integral members reads as its
                    // packed image; each leaf access takes the index.
                    let index = indices.into_iter().next().unwrap();
                    let image = if self.side_effect_free(node) {
                        self.container_element_image(path, container, index)?
                    } else {
                        None
                    };
                    return image.map(Some).ok_or_else(|| {
                        format!("container element access in {path} requires a scalar value")
                    });
                }
            } else if element.is_real() {
                IrContainerExpr::GetNestedReal { container, indices }
            } else if element.is_packed() {
                IrContainerExpr::GetNested { container, indices }
            } else {
                // A nested record element of integral members reads as its
                // packed image, as a one-level one does.
                return self
                    .record_element_image(path, node)?
                    .map(Some)
                    .ok_or_else(|| {
                        format!("nested container access in {path} requires a scalar value")
                    });
            };
            let (width, signed) = if element.is_real() {
                (0, false)
            } else {
                (element.width(), element.signed())
            };
            return Ok(Some(IrExpr::new(
                IrExprKind::Container(Box::new(operation)),
                width,
                signed,
                None,
            )));
        }
        // `ra[i]["k"]`: a string key of a staged nested array.
        if matches!(
            self.kind(node),
            NodeKind::Expr(ExprKind::ArraySelect { indices, .. }) if indices.len() > 1
        ) {
            if let Some((container, key)) = self.associative_string_element(node) {
                let element = self.model.containers[container].element.clone();
                if element.is_string() || element.is_handle() {
                    return Ok(None);
                }
                let key = self.lower_string(path, key)?;
                let (operation, width, signed) = if element.is_real() {
                    (IrContainerExpr::GetStringReal { container, key }, 0, false)
                } else if element.is_packed() {
                    (
                        IrContainerExpr::GetString { container, key },
                        element.width(),
                        element.signed(),
                    )
                } else {
                    return Err(format!(
                        "nested container access in {path} requires a scalar value"
                    ));
                };
                return Ok(Some(IrExpr::new(
                    IrExprKind::Container(Box::new(operation)),
                    width,
                    signed,
                    None,
                )));
            }
        }
        let operation = match self.kind(node) {
            NodeKind::Expr(ExprKind::BitSelect { base, index }) => {
                let Some(container) = self.container_of_select(node, *base) else {
                    return Ok(None);
                };
                let element = self.model.containers[container.ir].element.clone();
                if element.is_string() || element.is_handle() {
                    return Ok(None);
                }
                match self.model.containers[container.ir].kind {
                    IrContainerKind::Associative {
                        key: IrAssocKey::String,
                    } if element.is_real() => IrContainerExpr::GetStringReal {
                        container: container.ir,
                        key: self.lower_string(path, *index)?,
                    },
                    IrContainerKind::Associative {
                        key: IrAssocKey::String,
                    } => IrContainerExpr::GetString {
                        container: container.ir,
                        key: self.lower_string(path, *index)?,
                    },
                    _ if element.is_real() => IrContainerExpr::GetReal {
                        container: container.ir,
                        index: Box::new(self.lower_container_top_index(path, container.ir, *index)?),
                    },
                    _ if element.is_packed() => IrContainerExpr::Get {
                        container: container.ir,
                        index: Box::new(self.lower_container_top_index(path, container.ir, *index)?),
                    },
                    _ => {
                        return Err(format!(
                            "nested or aggregate container element access in `{path}` is not yet a scalar expression"
                        ))
                    }
                }
            }
            NodeKind::Expr(ExprKind::ArraySelect { base, indices }) => {
                let Some(container) = self.container_of_select(node, *base) else {
                    return Ok(None);
                };
                if indices.len() != 1 {
                    // A cell of a fixed-array element (`da[k][j]`).
                    if self.element_cell_select(node).is_some() {
                        return self.element_leaf_read(path, node);
                    }
                    // A byte of a string element is a string query.
                    if self.container_string_byte(node).is_some() {
                        return Ok(None);
                    }
                    return Err(format!(
                        "multidimensional resizable container access in `{path}` is not supported"
                    ));
                }
                // A row of a multidimensional class property is an unpacked
                // array, not a cell; its own operand forms read and write it.
                if self.model.containers[container.ir].element.is_packed()
                    && self.is_fixed_view_slice(node)
                {
                    return Err(crate::sim::codegen::error::located(
                        &self.source_location(node),
                        format!(
                            "this use of a row of a multidimensional class property in `{path}` is not supported; assign the row to or from an array variable, or print it (SIM-011)"
                        ),
                    ));
                }
                let element = self.model.containers[container.ir].element.clone();
                if element.is_string() || element.is_handle() {
                    return Ok(None);
                }
                match self.model.containers[container.ir].kind {
                    IrContainerKind::Associative {
                        key: IrAssocKey::String,
                    } if element.is_real() => IrContainerExpr::GetStringReal {
                        container: container.ir,
                        key: self.lower_string(path, indices[0])?,
                    },
                    IrContainerKind::Associative {
                        key: IrAssocKey::String,
                    } => IrContainerExpr::GetString {
                        container: container.ir,
                        key: self.lower_string(path, indices[0])?,
                    },
                    _ if element.is_real() => IrContainerExpr::GetReal {
                        container: container.ir,
                        index: Box::new(self.lower_container_top_index(path, container.ir, indices[0])?),
                    },
                    _ if element.is_packed() => IrContainerExpr::Get {
                        container: container.ir,
                        index: Box::new(self.lower_container_top_index(path, container.ir, indices[0])?),
                    },
                    _ => {
                        return Err(format!(
                            "nested or aggregate container element access in `{path}` is not yet a scalar expression"
                        ))
                    }
                }
            }
            NodeKind::MethodCall {
                name,
                receiver: Some(receiver),
                ..
            } => {
                if let Some((container, indices)) = self.nested_container_receiver(*receiver) {
                    if !matches!(name.as_str(), "size" | "num")
                        || !self.node(node).children[1..].is_empty()
                    {
                        return Err(format!(
                            "method `{name}` of a nested container element in `{path}` is not supported; only `size()` is"
                        ));
                    }
                    let indices = self.lower_container_path_indices(path, container, indices)?;
                    return Ok(Some(IrExpr::new(
                        IrExprKind::Container(Box::new(IrContainerExpr::NestedSize {
                            container,
                            indices,
                        })),
                        32,
                        true,
                        None,
                    )));
                }
                let Some(container) = self.container_of(*receiver) else {
                    return Ok(None);
                };
                let name = name.clone();
                let args = self.container_method_arguments(path, node, *receiver)?;
                if matches!(name.as_str(), "sum" | "product" | "and" | "or" | "xor")
                    && self.db.method_call_has_with_clause(node)
                {
                    if self.inline_method_needed(
                        path,
                        node,
                        *receiver,
                        container.ir,
                        super::inline_methods::InlineUse::Reduction,
                    )? {
                        let operation = match name.as_str() {
                            "sum" => IrContainerReduction::Sum,
                            "product" => IrContainerReduction::Product,
                            "and" => IrContainerReduction::BitAnd,
                            "or" => IrContainerReduction::BitOr,
                            _ => IrContainerReduction::BitXor,
                        };
                        return self
                            .lower_inline_reduction(
                                path,
                                node,
                                *receiver,
                                container.ir,
                                operation,
                                &name,
                            )
                            .map(Some);
                    }
                    let Some((callback, result_width, result_signed, result_two_state)) =
                        self.lower_container_method_callback(path, node, *receiver, container.ir)?
                    else {
                        return Err(format!(
                            "container reduction `{name}` in `{path}` has no with clause"
                        ));
                    };
                    return Ok(Some(IrExpr::new(
                        IrExprKind::Container(Box::new(IrContainerExpr::ReduceWith {
                            container: container.ir,
                            operation: match name.as_str() {
                                "sum" => IrContainerReduction::Sum,
                                "product" => IrContainerReduction::Product,
                                "and" => IrContainerReduction::BitAnd,
                                "or" => IrContainerReduction::BitOr,
                                _ => IrContainerReduction::BitXor,
                            },
                            callback,
                            result_width,
                            result_signed,
                            result_two_state,
                        })),
                        result_width,
                        result_signed,
                        None,
                    )));
                }
                if self.db.method_call_has_with_clause(node)
                    && !matches!(name.as_str(), "sum" | "product" | "and" | "or" | "xor")
                {
                    if matches!(
                        name.as_str(),
                        "find"
                            | "find_index"
                            | "find_first"
                            | "find_first_index"
                            | "find_last"
                            | "find_last_index"
                            | "min"
                            | "max"
                            | "unique"
                            | "unique_index"
                            | "sort"
                            | "rsort"
                    ) {
                        return Err(format!(
                            "array method `{name}` in `{path}` returns or mutates a container and is only valid in its statement/assignment context"
                        ));
                    }
                    return Err(format!(
                        "container method `{name}` with a `with` clause in `{path}` is not supported"
                    ));
                }
                match (name.as_str(), args.as_slice()) {
                    ("size" | "num", []) => IrContainerExpr::Size(container.ir),
                    ("sum" | "product" | "and" | "or" | "xor", []) => IrContainerExpr::Reduce {
                        container: container.ir,
                        operation: match name.as_str() {
                            "sum" => IrContainerReduction::Sum,
                            "product" => IrContainerReduction::Product,
                            "and" => IrContainerReduction::BitAnd,
                            "or" => IrContainerReduction::BitOr,
                            _ => IrContainerReduction::BitXor,
                        },
                    },
                    ("exists", [key]) => match self.model.containers[container.ir].kind {
                        IrContainerKind::Associative {
                            key: IrAssocKey::String,
                        } => IrContainerExpr::ExistsString {
                            container: container.ir,
                            key: self.lower_string(path, *key)?,
                        },
                        _ => IrContainerExpr::Exists {
                            container: container.ir,
                            key: Box::new(self.lower_container_index(path, *key)?),
                        },
                    },
                    ("pop_front" | "pop_back", [])
                        if !self.model.containers[container.ir].element.is_packed()
                            && !self.model.containers[container.ir].element.is_real() =>
                    {
                        // String, handle and record results have typed owners.
                        return Ok(None);
                    }
                    ("pop_front", []) => IrContainerExpr::QueuePopFront(container.ir),
                    ("pop_back", []) => IrContainerExpr::QueuePopBack(container.ir),
                    ("first" | "last" | "next" | "prev", [key]) => {
                        let direction = match name.as_str() {
                            "first" => IrAssocTraversal::First,
                            "last" => IrAssocTraversal::Last,
                            "next" => IrAssocTraversal::Next,
                            _ => IrAssocTraversal::Prev,
                        };
                        if matches!(
                            self.model.containers[container.ir].kind,
                            IrContainerKind::Associative {
                                key: IrAssocKey::String
                            }
                        ) {
                            let Some(key_object) = self.object_of(path, *key) else {
                                // A local, formal or property string.
                                let address = self.lower_string_actual_address(path, *key)?;
                                self.ensure_string_actual_writable(path, *key)?;
                                let key_name = address
                                    .strip_prefix('&')
                                    .ok_or_else(|| {
                                        format!(
                                            "string associative traversal key in `{path}` must be a string variable"
                                        )
                                    })?
                                    .to_owned();
                                return Ok(Some(IrExpr::new(
                                    IrExprKind::Container(Box::new(
                                        IrContainerExpr::AssocTraverseStringLocal {
                                            container: container.ir,
                                            direction,
                                            key_name,
                                        },
                                    )),
                                    32,
                                    true,
                                    None,
                                )));
                            };
                            if self.model.objects[key_object].ty != IrObjectType::String {
                                return Err(format!(
                                    "string associative traversal key in `{path}` must be a string variable"
                                ));
                            }
                            return Ok(Some(IrExpr::new(
                                IrExprKind::Container(Box::new(
                                    IrContainerExpr::AssocTraverseString {
                                        container: container.ir,
                                        direction,
                                        key_object,
                                    },
                                )),
                                32,
                                true,
                                None,
                            )));
                        }
                        if matches!(
                            self.model.containers[container.ir].kind,
                            IrContainerKind::Associative {
                                key: IrAssocKey::Wildcard
                            }
                        ) {
                            return Err(format!(
                                "associative array `{path}` uses a wildcard index; first/last/next/prev are illegal"
                            ));
                        }
                        if matches!(
                            self.model.containers[container.ir].kind,
                            IrContainerKind::Associative {
                                key: IrAssocKey::Handle { .. }
                            }
                        ) {
                            let (target, read) = self.lower_chandle_lvalue(path, *key)?;
                            return Ok(Some(class_key_traversal(
                                container.ir,
                                direction,
                                read,
                                target,
                                node.0.to_string(),
                            )));
                        }
                        let (key_address, key_signal, key_width, key_signed, key_two_state) =
                            match self.container_key_address(path, *key) {
                                Ok(address) => address,
                                Err(error) => {
                                    let Ok(target) = self.lower_lhs(path, *key) else {
                                        return Err(error);
                                    };
                                    return self
                                        .assoc_traverse_copied_key(
                                            path,
                                            node,
                                            *key,
                                            target,
                                            container.ir,
                                            direction,
                                        )
                                        .map(Some);
                                }
                            };
                        IrContainerExpr::AssocTraverse {
                            container: container.ir,
                            direction,
                            key_address,
                            key_signal,
                            key_width,
                            key_signed,
                            key_two_state,
                        }
                    }
                    _ => return Ok(None),
                }
            }
            _ => return Ok(None),
        };
        let (width, signed) = match &operation {
            IrContainerExpr::Size(_)
            | IrContainerExpr::AssocTraverse { .. }
            | IrContainerExpr::AssocTraverseString { .. }
            | IrContainerExpr::AssocTraverseStringLocal { .. } => (32, true),
            IrContainerExpr::Exists { .. } | IrContainerExpr::ExistsString { .. } => (32, true),
            IrContainerExpr::Reduce { container, .. } => {
                let container = &self.model.containers[*container];
                (container.element.width(), container.element.signed())
            }
            IrContainerExpr::ReduceWith {
                result_width,
                result_signed,
                ..
            } => (*result_width, *result_signed),
            IrContainerExpr::GetReal { .. } => (0, false),
            IrContainerExpr::GetStringReal { .. } => (0, false),
            _ => {
                let index = match &operation {
                    IrContainerExpr::Get { container, .. }
                    | IrContainerExpr::GetString { container, .. }
                    | IrContainerExpr::GetStringReal { container, .. } => *container,
                    IrContainerExpr::QueueFront(index)
                    | IrContainerExpr::QueueBack(index)
                    | IrContainerExpr::QueuePopFront(index)
                    | IrContainerExpr::QueuePopBack(index) => *index,
                    _ => unreachable!(),
                };
                let container = &self.model.containers[index];
                (container.element.width(), container.element.signed())
            }
        };
        Ok(Some(IrExpr::new(
            IrExprKind::Container(Box::new(operation)),
            width,
            signed,
            None,
        )))
    }
}

impl Codegen<'_> {
    /// A traversal whose key is not a plain packed variable (a `ref` formal,
    /// a member): the runtime updates a local copy, stored back afterwards.
    /// A method that finds nothing leaves the key's value unchanged.
    fn assoc_traverse_copied_key(
        &mut self,
        path: &str,
        node: NodeId,
        key: NodeId,
        target: IrLhs,
        container: usize,
        direction: IrAssocTraversal,
    ) -> Result<IrExpr, String> {
        let IrContainerKind::Associative {
            key:
                IrAssocKey::Integral {
                    width,
                    signed,
                    two_state,
                },
        } = self.model.containers[container].kind
        else {
            return Err(format!(
                "associative traversal key in `{path}` must be a whole packed variable"
            ));
        };
        let value = self.lower_expr(path, key)?;
        let value = IrExpr::resize_to(value, width, signed);
        let name = format!("_llg_key{}", node.0);
        let status = format!("_llg_found{}", node.0);
        let read = IrExpr::new(IrExprKind::LocalRead(name.clone()), width, signed, None);
        let traverse = IrExpr::new(
            IrExprKind::Container(Box::new(IrContainerExpr::AssocTraverse {
                container,
                direction,
                key_address: format!("&{name}"),
                key_signal: None,
                key_width: width,
                key_signed: signed,
                key_two_state: two_state,
            })),
            32,
            true,
            None,
        );
        Ok(IrExpr::new(
            IrExprKind::Sequence(Box::new(crate::sim::ir::IrSequenceExpr {
                statements: vec![
                    IrStmt::DeclLocal {
                        name,
                        width,
                        signed,
                        init: Some(Box::new(value)),
                        two_state,
                    },
                    IrStmt::DeclLocal {
                        name: status.clone(),
                        width: 32,
                        signed: true,
                        init: Some(Box::new(traverse)),
                        two_state: true,
                    },
                    IrStmt::Assign {
                        lhs: target,
                        rhs: read,
                        nba: false,
                    },
                ],
                value: IrExpr::new(IrExprKind::LocalRead(status), 32, true, None),
            })),
            32,
            true,
            None,
        ))
    }
}

/// A traversal of class-keyed `container` from the handle `read` yields, into
/// `target`: the runtime steps a packed copy of the key and a key that does
/// not move stores the same handle back. `tag` names the temporaries.
pub(in crate::sim::codegen) fn class_key_traversal(
    container: usize,
    direction: IrAssocTraversal,
    read: IrChandleExpr,
    target: ChandleTarget,
    tag: String,
) -> IrExpr {
    let name = format!("_llg_ckey{tag}");
    let status = format!("_llg_cfound{tag}");
    let key = IrExpr::new(
        IrExprKind::LocalRead(name.clone()),
        CLASS_KEY_WIDTH,
        false,
        None,
    );
    let traverse = IrExpr::new(
        IrExprKind::Container(Box::new(IrContainerExpr::AssocTraverse {
            container,
            direction,
            key_address: format!("&{name}"),
            key_signal: None,
            key_width: CLASS_KEY_WIDTH,
            key_signed: false,
            key_two_state: true,
        })),
        32,
        true,
        None,
    );
    let value = IrChandleExpr::ClassFromKey(Box::new(key));
    let store = match target {
        ChandleTarget::Object(index) => crate::sim::ir::IrObjectStmt::ChandleAssign(index, value),
        ChandleTarget::Local(local) => {
            crate::sim::ir::IrObjectStmt::ChandleAssignLocal(local, value)
        }
    };
    IrExpr::new(
        IrExprKind::Sequence(Box::new(crate::sim::ir::IrSequenceExpr {
            statements: vec![
                IrStmt::DeclLocal {
                    name,
                    width: CLASS_KEY_WIDTH,
                    signed: false,
                    init: Some(Box::new(class_key_expr(read))),
                    two_state: true,
                },
                IrStmt::DeclLocal {
                    name: status.clone(),
                    width: 32,
                    signed: true,
                    init: Some(Box::new(traverse)),
                    two_state: true,
                },
                IrStmt::Object(Box::new(store)),
            ],
            value: IrExpr::new(IrExprKind::LocalRead(status), 32, true, None),
        })),
        32,
        true,
        None,
    )
}

/// The packed form of a class handle key.
pub(in crate::sim::codegen) fn class_key_expr(handle: IrChandleExpr) -> IrExpr {
    IrExpr::new(
        IrExprKind::ObjectQuery(Box::new(crate::sim::ir::IrObjectQuery::ClassKey(handle))),
        CLASS_KEY_WIDTH,
        false,
        None,
    )
}
