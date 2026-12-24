//! Events.

use super::*;

/// The dimensions of a fixed event array.
type EventArrayDims = Vec<(i32, i32)>;

fn is_event_shape(shape: &TypeShape) -> bool {
    matches!(shape, TypeShape::Opaque { kind } if kind == "Event")
}

fn event_extents(dims: &[(i32, i32)]) -> Vec<u32> {
    dims.iter()
        .map(|(left, right)| left.abs_diff(*right))
        .collect()
}

fn event_dims_total(dims: &[(i32, i32)]) -> usize {
    dims.iter()
        .map(|(left, right)| left.abs_diff(*right) as usize + 1)
        .product()
}

impl<'a> Codegen<'a> {
    // ── Signal resolution ──────────────────────────────────────────────────

    pub(super) fn collect_named_event(
        &mut self,
        path: &str,
        declaration: NodeId,
        seen: &mut HashSet<String>,
    ) -> Result<(), String> {
        let name = self.node(declaration).name.clone();
        if name.is_empty() || !seen.insert(name.clone()) {
            return Ok(());
        }
        let Some(metadata) = self.db.event_array_meta(declaration) else {
            let global = self.event_global_name(path, &name);
            self.collect_event_global(path, declaration, global);
            return Ok(());
        };
        // Dynamic, queue and associative event arrays are resizable
        // containers of event handles (SV 6.17, 7.5-7.10): elements share
        // synchronization objects by identity. A fixed array of them
        // (`event d[2][$]`) is a fixed-size view of such containers.
        // So is a fixed array above the dense limit: its elements are then
        // stored on use (`rt/container/value_cells.c`), not declared one by
        // one.
        let element = self.event_container_element(declaration)?;
        let stored_on_use = metadata
            .dimensions()
            .iter()
            .try_fold(1u64, |total, bounds| {
                let (left, right) = (*bounds)?;
                total.checked_mul(i64::from(left).abs_diff(i64::from(right)).checked_add(1)?)
            })
            .is_none_or(|total| total > crate::sim::ir::LLG_DENSE_FIXED_ARRAY_CELLS);
        // The VPI catalog lists each element of a static array as its own
        // object, so such an array keeps one declaration per element there.
        let stored_on_use = stored_on_use && !self.vpi_catalog;
        let is_static = matches!(metadata.kind(), ArrayKind::Static);
        self.event_arrays_on_use |= stored_on_use && is_static;
        if !is_static || aggregates::element_nests_container(&element) || stored_on_use {
            let info = self.container_from_meta(path, &name, declaration, metadata, element)?;
            self.container_globals.insert(declaration, info);
            return Ok(());
        }
        let mut total = 1u64;
        let mut dims = Vec::with_capacity(metadata.dimensions().len());
        for (dimension, bounds) in metadata.dimensions().iter().enumerate() {
            let Some((left, right)) = bounds else {
                return Err(format!(
                    "named event array `{name}` in `{path}` has unresolved dimension {dimension}"
                ));
            };
            let extent = (i64::from(*left) - i64::from(*right)).unsigned_abs() + 1;
            total = total
                .checked_mul(extent)
                .ok_or_else(|| format!("named event array `{name}` in `{path}` is too large"))?;
            dims.push((*left, *right));
        }
        if dims.is_empty() {
            return Err(format!(
                "named event array `{name}` in `{path}` has no dimensions"
            ));
        }
        if total > crate::sim::ir::LLG_MAX_EVENT_ARRAY_ELEMENTS {
            return Err(format!(
                "named event array `{name}` in `{path}` has {total} elements, above the limit \
                 of {} (LLG_MAX_EVENT_ARRAY_ELEMENTS) of a model that keeps the VPI catalog: \
                 the catalog lists each element of a fixed event array",
                crate::sim::ir::LLG_MAX_EVENT_ARRAY_ELEMENTS
            ));
        }
        for linear in 0..total {
            let info = self.new_event_info(self.c_name("E", path, &[&name, &linear.to_string()]));
            self.event_elements.insert((declaration, linear), info);
        }
        let elements = (0..total)
            .map(|linear| {
                self.event_elements
                    .get(&(declaration, linear))
                    .map(|info| info.ir)
                    .ok_or_else(|| {
                        format!("named event array `{name}` in `{path}` lost element {linear}")
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let array = self.model.events.len();
        self.model.events.push(crate::sim::ir::IrEvent::new_array(
            self.event_global_name(path, &name),
            dims,
            elements,
        ));
        self.event_arrays.insert(declaration, array);
        if let Some(initializer) = metadata.initializer() {
            self.reserve_initializer_order(declaration);
            self.event_initializers
                .push((declaration, initializer, path.to_owned()));
        }
        Ok(())
    }

    /// The element of an event array held in container storage: the element
    /// of its declared type, so that an array of event queues
    /// (`event w[$][$]`, `event d[2][$]`) nests like containers of other
    /// element types.
    pub(super) fn event_container_element(
        &self,
        declaration: NodeId,
    ) -> Result<IrContainerElement, String> {
        match self
            .query_descriptor(declaration)
            .map(|descriptor| &descriptor.shape)
        {
            Some(TypeShape::Container { element, .. } | TypeShape::FixedArray { element, .. }) => {
                lower_container_element(element)
            }
            _ => Ok(IrContainerElement::Event),
        }
    }

    /// The model event of `declaration`, a static scalar event of `path`. Its
    /// initializer joins the static initialization schedule.
    pub(in super::super) fn collect_event_global(
        &mut self,
        path: &str,
        declaration: NodeId,
        global: String,
    ) {
        let info = self.new_event_info(global);
        self.event_globals.insert(declaration, info);
        if let Some(initializer) = self.db.var_initializer(declaration) {
            self.reserve_initializer_order(declaration);
            self.event_initializers
                .push((declaration, initializer, path.to_owned()));
        }
    }

    pub(in super::super) fn emit_event_initializers(&mut self) -> Result<(), String> {
        for (declaration, initializer, path) in std::mem::take(&mut self.event_initializers) {
            self.inst = self.initializer_environment(declaration).ok_or_else(|| {
                format!(
                    "initializer for event `{}` has no owning instance",
                    self.node(declaration).name
                )
            })?;
            self.depth_arg = "0".into();
            let statement = self.event_initializer(&path, declaration, initializer)?;
            self.record_initializer_source(declaration, initializer);
            let identity = self.declaration_identity(declaration)?;
            self.declaration_statements.push((identity, statement));
        }
        Ok(())
    }

    /// The assignment of its initializer to an event variable or a fixed
    /// array of events (SV 6.17).
    pub(in super::super) fn event_initializer(
        &mut self,
        path: &str,
        declaration: NodeId,
        initializer: NodeId,
    ) -> Result<IrStmt, String> {
        let target = EventTarget {
            declaration,
            indices: Vec::new(),
            access: None,
        };
        if self.event_arrays.contains_key(&declaration) {
            return self.event_array_assignment(path, &target, initializer);
        }
        Ok(IrStmt::EventAssign {
            target: self.event_ref_of(&target, path)?,
            source: self.lower_event_source(path, initializer)?,
        })
    }

    /// The event whose synchronization object `node` names as a value;
    /// `None` is null.
    pub(in super::super) fn lower_event_source(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrEventRef>, String> {
        if let Some(source) = self.event_target_of(node) {
            return self.event_ref_of(&source, path).map(Some);
        }
        if let Some((container, back)) = self
            .queue_pop_call(node)
            .filter(|(container, _)| self.model.containers[*container].element.is_event())
        {
            return Ok(Some(IrEventRef::Handle(Box::new(
                IrChandleExpr::QueuePop { container, back },
            ))));
        }
        if self.is_null_event_expression(node) {
            return Ok(None);
        }
        Err(format!(
            "named event assignment in `{path}` requires another event handle or null"
        ))
    }

    /// The position, among the rows of as many dimensions as `target` has
    /// constant indices, of the one they select in an array of `dims`.
    fn event_array_offset(
        &self,
        path: &str,
        target: &EventTarget,
        dims: &[(i32, i32)],
    ) -> Result<u64, String> {
        let name = &self.node(target.declaration).name;
        let mut linear = 0u64;
        for ((left, right), index) in dims.iter().zip(&target.indices) {
            let value = self.eval_bound_i128(*index).map_err(|_| {
                format!("named event array index for `{name}` in `{path}` must be a known constant")
            })?;
            let (left, right) = (i128::from(*left), i128::from(*right));
            if value < left.min(right) || value > left.max(right) {
                return Err(format!(
                    "named event array index for `{name}` in `{path}` is out of range"
                ));
            }
            linear = u64::try_from(left.abs_diff(right) + 1)
                .ok()
                .and_then(|extent| linear.checked_mul(extent))
                .and_then(|row| row.checked_add(u64::try_from(left.abs_diff(value)).ok()?))
                .ok_or_else(|| {
                    format!("named event array index for `{name}` in `{path}` is too large")
                })?;
        }
        Ok(linear)
    }

    /// The elements, in storage order, of the fixed event array or row of one
    /// that `target` names, with the dimensions below its indices.
    pub(in super::super) fn event_array_elements(
        &self,
        path: &str,
        target: &EventTarget,
    ) -> Result<Option<(Vec<usize>, EventArrayDims)>, String> {
        if target.access.is_some() || !self.event_arrays.contains_key(&target.declaration) {
            return Ok(None);
        }
        let Some(array) = self
            .event_arrays
            .get(&target.declaration)
            .map(|array| &self.model.events[*array])
        else {
            return Ok(None);
        };
        let dims = array.array_dims().unwrap_or_default();
        if target.indices.len() >= dims.len() {
            return Ok(None);
        }
        let first = self.event_array_offset(path, target, dims)?;
        let first = usize::try_from(first).map_err(|error| error.to_string())?;
        let dims = dims[target.indices.len()..].to_vec();
        let count = event_dims_total(&dims);
        let elements = array.array_elements();
        Ok(elements
            .get(first * count..(first + 1) * count)
            .map(|row| (row.to_vec(), dims)))
    }

    /// The sources of the `dims` events the fixed event array value `node`
    /// holds, in storage order.
    fn event_array_sources(
        &mut self,
        path: &str,
        node: NodeId,
        dims: &[(i32, i32)],
        sources: &mut Vec<Option<IrEventRef>>,
    ) -> Result<(), String> {
        if let Some(operands) = self.assignment_pattern_operands(path, node)? {
            let element = self.event_element_descriptor(node);
            let mut cells = Vec::new();
            self.flatten_multidimensional_pattern(
                path,
                dims,
                operands,
                element.as_ref(),
                &mut cells,
            )
            .map_err(|error| self.locate_error(node, error))?;
            for cell in cells {
                let source = self.lower_event_source(path, cell)?;
                sources.push(source);
            }
            return Ok(());
        }
        let array = match self.event_target_of(node) {
            Some(target) => self.event_array_elements(path, &target)?,
            None => None,
        };
        match array {
            Some((elements, source)) if event_extents(&source) == event_extents(dims) => {
                sources.extend(elements.into_iter().map(|e| Some(IrEventRef::Static(e))));
                Ok(())
            }
            _ => Err(self.locate_error(
                node,
                format!(
                    "a fixed event array in `{path}` is assigned from an assignment pattern or a fixed event array of the same size"
                ),
            )),
        }
    }

    /// The element type of the (multidimensional) fixed array `node` holds.
    fn event_element_descriptor(&self, node: NodeId) -> Option<TypeDescriptor> {
        let mut descriptor = self.query_descriptor(node)?;
        while let TypeShape::FixedArray { element, .. } = &descriptor.shape {
            descriptor = element;
        }
        Some(descriptor.clone())
    }

    /// The assignment of `value` to the fixed event array (or row of one)
    /// `target`: every source handle is read before the first element is
    /// written, so a value may name the target's own elements (SV 10.4.1).
    pub(in super::super) fn event_array_assignment(
        &mut self,
        path: &str,
        target: &EventTarget,
        value: NodeId,
    ) -> Result<IrStmt, String> {
        let (elements, dims) = self.event_array_elements(path, target)?.ok_or_else(|| {
            format!(
                "named event array `{}` in `{path}` requires {} indices",
                self.node(target.declaration).name,
                self.event_rank(target.declaration)
            )
        })?;
        let mut sources = Vec::with_capacity(elements.len());
        self.event_array_sources(path, value, &dims, &mut sources)?;
        let mut statements = Vec::new();
        for (position, source) in sources.iter_mut().enumerate() {
            if let Some(read) = source.take() {
                let name = format!("_llg_ev{}_{position}", value.0);
                statements.push(IrStmt::EventCapture {
                    name: name.clone(),
                    source: read,
                });
                *source = Some(IrEventRef::Captured(name));
            }
        }
        for (element, source) in elements.into_iter().zip(sources) {
            statements.push(IrStmt::EventAssign {
                target: IrEventRef::Static(element),
                source,
            });
        }
        Ok(IrStmt::Block(statements))
    }

    /// Whether the fixed event arrays `a` and `b` (or rows of them) hold the
    /// same events; `None` when neither is one.
    pub(in super::super) fn event_array_equality(
        &mut self,
        path: &str,
        a: NodeId,
        b: NodeId,
    ) -> Result<Option<IrExpr>, String> {
        let mut dims = None;
        for node in [a, b] {
            if let Some(target) = self.event_target_of(node) {
                if let Some((_, array)) = self.event_array_elements(path, &target)? {
                    dims = Some(array);
                }
            }
        }
        let Some(dims) = dims else {
            return Ok(None);
        };
        let (mut left, mut right) = (Vec::new(), Vec::new());
        self.event_array_sources(path, a, &dims, &mut left)?;
        self.event_array_sources(path, b, &dims, &mut right)?;
        let object = |event: Option<IrEventRef>| {
            event.map_or(IrChandleExpr::Null, |event| {
                IrChandleExpr::EventObject(Box::new(event))
            })
        };
        let mut equal: Option<IrExpr> = None;
        for (a, b) in left.into_iter().zip(right) {
            let pair = IrExpr::new(
                IrExprKind::ObjectQuery(Box::new(crate::sim::ir::IrObjectQuery::ChandleEq(
                    object(a),
                    object(b),
                ))),
                1,
                false,
                None,
            );
            equal = Some(match equal {
                None => pair,
                Some(so_far) => IrExpr::new(
                    IrExprKind::Bin {
                        op: IrBinOp::LogAnd,
                        a: Box::new(so_far),
                        b: Box::new(pair),
                    },
                    1,
                    false,
                    None,
                ),
            });
        }
        Ok(equal)
    }

    fn event_rank(&self, declaration: NodeId) -> usize {
        self.db
            .event_array_meta(declaration)
            .map_or(0, |metadata| metadata.dimensions().len())
    }

    pub(in super::super) fn new_event_info(&mut self, global: String) -> EventInfo {
        let ir = self.model.events.len();
        let info = EventInfo { global, ir };
        self.model.events.push(IrEvent::new(info.global.clone()));
        self.events.push(info.clone());
        info
    }

    /// Resolve an event expression to its declaration and any unpacked-array
    /// indices. The expression remains owned by the DB until this point so a
    /// reassigned handle can be lowered separately from its synchronization
    /// object.
    pub(in super::super) fn event_target_of(&self, node: NodeId) -> Option<EventTarget> {
        let clocking = self
            .db
            .resolve_clocking_member(node)
            .or_else(|| self.db.is_clocking_block(node).then_some(node))
            .or_else(|| match self.kind(node) {
                NodeKind::Expr(ExprKind::Ref {
                    target: Some(target),
                }) if self.db.is_clocking_block(*target) => Some(*target),
                NodeKind::Expr(ExprKind::HierPath { refs, .. }) => refs
                    .iter()
                    .flatten()
                    .copied()
                    .find(|target| self.db.is_clocking_block(*target)),
                _ => None,
            });
        if let Some(block) = clocking.filter(|block| self.db.is_clocking_block(*block)) {
            return Some(EventTarget {
                declaration: block,
                indices: Vec::new(),
                access: None,
            });
        }
        // A clocking block or named event through a virtual interface
        // (`@(vif.cb)`, `-> vif.e`): the bound instance's event, read from
        // the handle when the operation is issued.
        if self.is_virtual_event(node) {
            return Some(EventTarget {
                declaration: node,
                indices: Vec::new(),
                access: Some(node),
            });
        }
        if let Some(field) = self
            .class_field_target(node)
            .filter(|field| self.is_class_event_field(*field))
        {
            return Some(EventTarget {
                declaration: field,
                indices: Vec::new(),
                access: Some(node),
            });
        }
        // A call of a function returning an event is a handle value: the
        // operation that consumes it calls the function then.
        if self.event_function_call(node) {
            return Some(EventTarget {
                declaration: node,
                indices: Vec::new(),
                access: None,
            });
        }
        if self.is_native_conditional(node, is_event_shape) {
            return Some(EventTarget {
                declaration: node,
                indices: Vec::new(),
                access: None,
            });
        }
        match self.kind(node) {
            NodeKind::NamedEvent => Some(EventTarget {
                declaration: node,
                indices: Vec::new(),
                access: None,
            }),
            // Inside a function returning an event, its name is the result
            // variable (SV 13.4.1).
            NodeKind::Expr(ExprKind::Ref {
                target: Some(target),
            }) if self.is_event_return(*target) => Some(EventTarget {
                declaration: *target,
                indices: Vec::new(),
                access: None,
            }),
            NodeKind::Var { .. }
                if self.event_globals.contains_key(&node)
                    || self.event_arrays.contains_key(&node)
                    || self.db.event_array_meta(node).is_some() =>
            {
                Some(EventTarget {
                    declaration: node,
                    indices: Vec::new(),
                    access: None,
                })
            }
            // A sequence instance whose endpoint exists names its event
            // (see `assertions::endpoints`).
            NodeKind::Expr(ExprKind::AssertionInstance { .. })
                if self.event_globals.contains_key(&node) =>
            {
                Some(EventTarget {
                    declaration: node,
                    indices: Vec::new(),
                    access: None,
                })
            }
            NodeKind::FuncArg { ty, .. } if ty.kind == "event" => Some(EventTarget {
                declaration: node,
                indices: Vec::new(),
                access: None,
            }),
            NodeKind::FuncArg { .. } | NodeKind::Array { .. } if self.is_event_container(node) => {
                Some(EventTarget {
                    declaration: node,
                    indices: Vec::new(),
                    access: None,
                })
            }
            NodeKind::Expr(ExprKind::Ref {
                target: Some(target),
            }) if (matches!(self.kind(*target), NodeKind::NamedEvent)
                || matches!(self.kind(*target), NodeKind::Var { .. })
                    && (self.event_globals.contains_key(target)
                        || self.event_arrays.contains_key(target)
                        || self.db.event_array_meta(*target).is_some()))
                || matches!(self.kind(*target), NodeKind::FuncArg { ty, .. } if ty.kind == "event")
                || self.is_event_container(*target) =>
            {
                Some(EventTarget {
                    declaration: *target,
                    indices: Vec::new(),
                    access: None,
                })
            }
            NodeKind::Expr(ExprKind::ArraySelect { base, indices }) => {
                let mut target = self.event_target_of(*base)?;
                target.indices.extend(indices.iter().copied());
                // The path below the select names the object that holds a
                // class container property.
                if self
                    .container_globals
                    .get(&target.declaration)
                    .is_some_and(|container| {
                        self.model.containers[container.ir].class_field.is_some()
                    })
                {
                    target.access = Some(node);
                }
                Some(target)
            }
            NodeKind::Expr(ExprKind::ScopeRef { target }) => self.event_target_of(*target),
            NodeKind::Expr(ExprKind::Cast { operand, .. }) => self.event_target_of(*operand),
            NodeKind::Expr(ExprKind::HierPath { refs, .. }) => refs
                .iter()
                .rev()
                .copied()
                .flatten()
                .find(|target| {
                    matches!(self.kind(*target), NodeKind::NamedEvent)
                        || matches!(self.kind(*target), NodeKind::Var { .. })
                            && (self.event_globals.contains_key(target)
                                || self.event_arrays.contains_key(target)
                                || self.db.event_array_meta(*target).is_some())
                })
                .map(|declaration| EventTarget {
                    declaration,
                    indices: Vec::new(),
                    access: None,
                }),
            _ => None,
        }
    }

    /// Whether an operand `node` is an event or a fixed event array, as
    /// opposed to a whole container of events.
    pub(in super::super) fn event_operand(&self, node: NodeId) -> bool {
        self.event_target_of(node).is_some_and(|target| {
            !target.indices.is_empty() || !self.container_globals.contains_key(&target.declaration)
        })
    }

    /// Whether `node` calls a function that returns an event.
    pub(in super::super) fn event_function_call(&self, node: NodeId) -> bool {
        let (name, callee) = match self.kind(node) {
            NodeKind::FuncCall {
                is_task: false,
                name,
                callee,
                ..
            } => (name, *callee),
            NodeKind::MethodCall { name, callee, .. } if self.is_class_method_call(node) => {
                (name, *callee)
            }
            _ => return false,
        };
        self.resolve_callee_env(self.inst, name, false, callee)
            .is_ok_and(|(function, _)| self.is_event_return(function))
    }

    /// The triggered property is invoked on a hierarchical event identifier
    /// (SV 15.5.3), not on a function result; industry-standard behaviour
    /// rejects `f().triggered` too.
    pub(in super::super) fn reject_triggered_of_call(
        &self,
        path: &str,
        receiver: NodeId,
    ) -> Result<(), String> {
        if self.event_function_call(receiver) {
            let error = format!(
                "the triggered property needs an event identifier, not the result of function `{}`, in `{path}`",
                self.node(receiver).name
            );
            return Err(self.locate_error(receiver, error));
        }
        Ok(())
    }

    /// Whether `field` is an instance `event` property of a class.
    pub(in super::super) fn is_class_event_field(&self, field: NodeId) -> bool {
        self.class_fields
            .get(&field)
            .and_then(|(class, index)| self.model.classes.get(*class)?.fields.get(*index))
            .is_some_and(|layout| layout.event)
    }

    /// The object storage of the instance `event` property `access` selects:
    /// a native access symbol naming the handle slot of the receiver's
    /// field, readable as a chandle and writable by a chandle store.
    pub(in super::super) fn class_event_slot(
        &mut self,
        path: &str,
        access: NodeId,
        field: NodeId,
    ) -> Result<String, String> {
        let (class, index) = self.class_fields.get(&field).copied().ok_or_else(|| {
            format!(
                "event property `{}` in `{path}` has no class layout",
                self.node(field).name
            )
        })?;
        let receiver = self.class_receiver_for(path, access, field)?;
        Ok(self.native_access_symbol(
            receiver,
            crate::sim::ir::IrNativeAccessKind::ClassField {
                class,
                field: index,
            },
        ))
    }

    /// The handle storage of the event that `target` reaches through
    /// `access`: a class property's slot in its object, or the event of the
    /// interface instance a virtual interface binds.
    pub(in super::super) fn event_access_slot(
        &mut self,
        path: &str,
        access: NodeId,
        target: &EventTarget,
    ) -> Result<String, String> {
        if let Some(slot) = self.virtual_event_slot(path, access)? {
            return Ok(slot);
        }
        if self.container_globals.contains_key(&target.declaration) || self.is_virtual_event(access)
        {
            return Err(self.locate_error(
                access,
                format!(
                    "an element of an event array of a class object or a virtual interface as an output, inout or ref event actual is not supported in `{path}`"
                ),
            ));
        }
        self.class_event_slot(path, access, target.declaration)
    }

    /// The handle slot of the element of a fixed or dynamic event array in
    /// container storage that `target` selects (a module or automatic array
    /// whose elements are stored on use): an element access the call binds
    /// as it binds a class property's slot. `None` for any other target.
    fn event_element_slot(
        &mut self,
        path: &str,
        target: &EventTarget,
    ) -> Result<Option<String>, String> {
        let Some(container) = self.container_globals.get(&target.declaration).cloned() else {
            return Ok(None);
        };
        if target.indices.is_empty()
            || !matches!(
                self.model.containers[container.ir].kind,
                crate::sim::ir::IrContainerKind::Dynamic
            )
            || !self
                .container_element_type(container.ir, target.indices.len())
                .is_some_and(|element| element.is_event())
        {
            return Ok(None);
        }
        let indices =
            self.lower_container_path_indices(path, container.ir, target.indices.clone())?;
        Ok(Some(self.native_access_symbol(
            IrChandleExpr::ContainerElement {
                container: container.ir,
                indices,
                key: None,
                write: true,
            },
            crate::sim::ir::IrNativeAccessKind::ElementItem {
                ty: crate::sim::ir::IrClassFieldType::Chandle,
            },
        )))
    }

    /// The call operand binding an output, inout or `ref` event formal to
    /// the caller's handle storage. A class property's handle lives in its
    /// object's slot, which a `ref` formal addresses and an output or inout
    /// formal copies in and back (`IrCallArg::EventSlot`).
    pub(in super::super) fn event_handle_argument(
        &mut self,
        path: &str,
        formal: NodeId,
        target: &EventTarget,
    ) -> Result<IrCallArg, String> {
        if let Some(access) = target.access {
            let slot = self.event_access_slot(path, access, target)?;
            self.class_event_ref_bound |= self.is_ref_formal(formal);
            return Ok(IrCallArg::EventSlot(format!("&{slot}")));
        }
        if let Some(slot) = self.event_element_slot(path, target)? {
            return Ok(IrCallArg::EventSlot(format!("&{slot}")));
        }
        let event = self.event_ref_of(target, path)?;
        if matches!(event, IrEventRef::Null | IrEventRef::Handle(_)) {
            return Err(format!(
                "event actual for output, inout or ref formal `{}` in `{path}` must be an event variable",
                self.node(formal).name
            ));
        }
        Ok(IrCallArg::EventAddr(event))
    }

    /// The operand of event formal `formal` in a call that yields a value,
    /// and whether it passes by address with the outputs. An input receives
    /// the actual's handle, which shares its synchronization object (SV
    /// 15.5.5). An output or inout bound to a class event property works on
    /// a copy of the handle that the call stores back at its return.
    pub(in super::super) fn event_call_argument(
        &mut self,
        path: &str,
        function: &str,
        formal: NodeId,
        is_out: bool,
        actual: NodeId,
    ) -> Result<(bool, IrCallArg), String> {
        if is_out || self.is_ref_formal(formal) {
            let target = self.event_target_of(actual).ok_or_else(|| {
                format!(
                    "event actual for formal `{}` in `{path}` is not a named event handle",
                    self.node(formal).name
                )
            })?;
            return Ok((true, self.event_handle_argument(path, formal, &target)?));
        }
        let event = if self.is_null_event_expression(actual) {
            IrEventRef::Null
        } else {
            let target = self.event_target_of(actual).ok_or_else(|| {
                format!(
                    "event actual for formal `{}` of `{function}` in `{path}` is not an event handle",
                    self.node(formal).name
                )
            })?;
            self.event_ref_of(&target, path)?
        };
        Ok((false, IrCallArg::EventVal(event)))
    }

    /// Whether `node` declares resizable container storage of events (at any
    /// nesting depth), such as an event-queue formal or local.
    fn is_event_container(&self, node: NodeId) -> bool {
        let Some(container) = self.container_globals.get(&node) else {
            return false;
        };
        let mut element = &self.model.containers[container.ir].element;
        while let IrContainerElement::Container { element: inner, .. } = element {
            element = inner;
        }
        element.is_event()
    }

    pub(in super::super) fn is_null_event_expression(&self, node: NodeId) -> bool {
        match self.kind(node) {
            NodeKind::Expr(ExprKind::Constant {
                const_type: ConstantType::Null,
                ..
            }) => true,
            NodeKind::Expr(ExprKind::Cast { operand, .. }) => {
                self.is_null_event_expression(*operand)
            }
            _ => false,
        }
    }

    /// Model index of a captured named-event expression.
    pub(in super::super) fn event_index_of(
        &self,
        target: &EventTarget,
        scope_path: &str,
    ) -> Result<usize, String> {
        if let Some(metadata) = self.db.event_array_meta(target.declaration) {
            if target.indices.len() != metadata.dimensions().len() {
                return Err(format!(
                    "named event array `{}` in `{scope_path}` requires {} indices",
                    self.node(target.declaration).name,
                    metadata.dimensions().len()
                ));
            }
            let dims = metadata
                .dimensions()
                .iter()
                .map(|bounds| {
                    bounds.ok_or_else(|| {
                        format!(
                            "named event array `{}` in `{scope_path}` has unresolved bounds",
                            self.node(target.declaration).name
                        )
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let linear = self.event_array_offset(scope_path, target, &dims)?;
            return self
                .event_elements
                .get(&(target.declaration, linear))
                .map(|info| info.ir)
                .ok_or_else(|| {
                    format!(
                        "cannot resolve named event array element `{}` in `{scope_path}`",
                        self.node(target.declaration).name
                    )
                });
        }
        if !target.indices.is_empty() {
            return Err(format!(
                "named event `{}` in `{scope_path}` is not an array",
                self.node(target.declaration).name
            ));
        }
        self.event_globals
            .get(&target.declaration)
            .map(|info| info.ir)
            .ok_or_else(|| {
                format!(
                    "cannot resolve named event reference `{}` in `{scope_path}`",
                    self.node(target.declaration).name
                )
            })
    }

    /// Lower an event target without losing a runtime array index. Constant
    /// selects retain the compact scalar handle path; variable selects carry
    /// typed index expressions to the runtime pointer table.
    /// The event an event control or blocking trigger binds: a missing entry of an
    /// associative event array comes into existence here, so a later wait
    /// or trigger of the same key names the same event. A read of the
    /// element (`.triggered`, an assignment source) creates nothing.
    pub(in super::super) fn bound_event_ref_of(
        &mut self,
        target: &EventTarget,
        scope_path: &str,
    ) -> Result<IrEventRef, String> {
        let event = self.event_ref_of(target, scope_path)?;
        let IrEventRef::Handle(handle) = event else {
            return Ok(event);
        };
        let entry = match *handle {
            IrChandleExpr::AssociativeGet { container, key } => IrChandleExpr::EventEntry {
                container,
                index: None,
                key: Some(key),
            },
            IrChandleExpr::ContainerGet { container, index }
                if matches!(
                    self.model.containers[container].kind,
                    IrContainerKind::Associative { .. }
                ) =>
            {
                IrChandleExpr::EventEntry {
                    container,
                    index: Some(index),
                    key: None,
                }
            }
            other => other,
        };
        Ok(IrEventRef::Handle(Box::new(entry)))
    }

    pub(in super::super) fn event_ref_of(
        &mut self,
        target: &EventTarget,
        scope_path: &str,
    ) -> Result<IrEventRef, String> {
        if let Some((predicate, then, otherwise)) =
            self.lower_native_conditional_parts(scope_path, target.declaration, is_event_shape)?
        {
            // An ambiguous predicate yields the common event of the operands
            // or null (11.4.11, decision SD10-D3).
            let then = self.lower_event_identity(scope_path, then)?;
            let otherwise = self.lower_event_identity(scope_path, otherwise)?;
            return Ok(IrEventRef::Handle(Box::new(IrChandleExpr::Conditional {
                predicate: Box::new(predicate),
                then: Box::new(then),
                otherwise: Box::new(otherwise),
            })));
        }
        if self.event_function_call(target.declaration) {
            if !target.indices.is_empty() {
                return Err(format!(
                    "the event result of `{}` cannot be indexed in `{scope_path}`",
                    self.node(target.declaration).name
                ));
            }
            // The returned synchronization object, read where the operation
            // is issued like a container element's.
            return Ok(IrEventRef::Handle(Box::new(
                self.lower_chandle(scope_path, target.declaration)?,
            )));
        }
        if self.is_event_return(target.declaration) {
            // The result variable is the function's native return slot.
            if !target.indices.is_empty()
                || self.func.as_ref().and_then(|function| function.ret_node)
                    != Some(target.declaration)
            {
                return Err(format!(
                    "the result variable of event function `{}` is only an event inside its body in `{scope_path}`",
                    self.node(target.declaration).name
                ));
            }
            return Ok(IrEventRef::Handle(Box::new(IrChandleExpr::LocalRead(
                "_ret".to_owned(),
            ))));
        }
        if let Some(access) = target.access {
            if let Some(event) = self.virtual_event_ref(scope_path, access)? {
                return Ok(event);
            }
            if let Some(container) = self.container_of_select(access, target.declaration) {
                return Ok(IrEventRef::Handle(Box::new(self.container_event_handle(
                    scope_path,
                    container.ir,
                    &target.indices,
                )?)));
            }
            if !target.indices.is_empty() {
                return Err(format!(
                    "event property `{}` cannot be indexed in `{scope_path}`",
                    self.node(target.declaration).name
                ));
            }
            let slot = self.class_event_slot(scope_path, access, target.declaration)?;
            return Ok(IrEventRef::Handle(Box::new(IrChandleExpr::LocalRead(slot))));
        }
        if let Some(binding) = self.capture_binding(target.declaration) {
            if binding.storage.kind() == StorageKind::Event && target.indices.is_empty() {
                return Ok(IrEventRef::Captured(Self::capture_local_name(
                    binding.storage,
                )));
            }
        }
        if let Some(name) = self.local_event_handles.get(&target.declaration) {
            if !target.indices.is_empty() {
                return Err(format!(
                    "automatic event `{}` cannot be indexed in `{scope_path}`",
                    self.node(target.declaration).name
                ));
            }
            return Ok(IrEventRef::Captured(name.clone()));
        }
        if let Some(event) = self
            .func
            .as_ref()
            .and_then(|function| function.event_args.get(&target.declaration))
        {
            if !target.indices.is_empty() {
                return Err(format!(
                    "event formal `{}` cannot be indexed in `{scope_path}`",
                    self.node(target.declaration).name
                ));
            }
            return Ok(event.clone());
        }
        if let Some(container) = self.container_globals.get(&target.declaration).cloned() {
            return Ok(IrEventRef::Handle(Box::new(self.container_event_handle(
                scope_path,
                container.ir,
                &target.indices,
            )?)));
        }
        if matches!(
            self.kind(target.declaration),
            NodeKind::FuncArg { ty, .. } if ty.kind == "event"
        ) {
            // Event-formal definitions are never called through a C ABI
            // function: call sites inline them so the handle identity remains
            // an alias of the actual. Keep the separately emitted body
            // structurally valid for model construction; its null fallback is
            // unreachable from an admitted call.
            return Ok(IrEventRef::Null);
        }
        if self.db.event_array_meta(target.declaration).is_some() {
            if target.indices.len()
                != self
                    .db
                    .event_array_meta(target.declaration)
                    .expect("event metadata checked above")
                    .dimensions()
                    .len()
            {
                return Err(format!(
                    "named event array `{}` requires {} indices",
                    self.node(target.declaration).name,
                    self.db
                        .event_array_meta(target.declaration)
                        .expect("event metadata checked above")
                        .dimensions()
                        .len()
                ));
            }
            if target
                .indices
                .iter()
                .all(|index| self.eval_bound_i128(*index).is_ok())
            {
                return Ok(IrEventRef::Static(self.event_index_of(target, scope_path)?));
            }
            let array = self
                .event_arrays
                .get(&target.declaration)
                .copied()
                .ok_or_else(|| {
                    format!(
                        "cannot resolve named event array `{}` in `{scope_path}`",
                        self.node(target.declaration).name
                    )
                })?;
            let indices = target
                .indices
                .iter()
                .map(|index| {
                    let expression = self.lower_expr(scope_path, *index)?;
                    if expression.is_real() {
                        return Err(format!(
                            "named event array index for `{}` in `{scope_path}` must be integral",
                            self.node(target.declaration).name
                        ));
                    }
                    Ok(expression)
                })
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(IrEventRef::Array { array, indices });
        }
        Ok(IrEventRef::Static(self.event_index_of(target, scope_path)?))
    }
}
