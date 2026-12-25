//! Descriptor-backed native values (SIM-003).

use super::*;

fn leaf_matches(element: &IrContainerElement, ty: IrClassFieldType) -> bool {
    match (element, ty) {
        (
            IrContainerElement::Packed {
                width,
                signed,
                two_state,
            },
            IrClassFieldType::Packed {
                width: leaf_width,
                signed: leaf_signed,
                two_state: leaf_two_state,
            },
        ) => *width == leaf_width && *signed == leaf_signed && *two_state == leaf_two_state,
        (IrContainerElement::Real { shortreal }, IrClassFieldType::Real { shortreal: leaf }) => {
            *shortreal == leaf
        }
        (IrContainerElement::String, IrClassFieldType::String)
        | (IrContainerElement::Chandle, IrClassFieldType::Chandle) => true,
        (IrContainerElement::Opaque { kind, .. }, IrClassFieldType::Chandle) => {
            crate::sim::ir::is_class_handle_kind(kind)
        }
        _ => false,
    }
}

impl Validator<'_> {
    /// Types, storage names and type references of every native value.
    pub(super) fn validate_native_tables(&self) -> ValidationResult {
        for (index, ty) in self.model.native_types.iter().enumerate() {
            validate_native_type(ty, format_args!("native_types[{index}]"))?;
        }
        for (index, value) in self.model.native_values.iter().enumerate() {
            let path = format_args!("native_values[{index}]");
            if value.ty >= self.model.native_types.len() {
                return self.fail(path, "native value type is out of bounds");
            }
            if !value.activation && value.c_name.is_empty() {
                return self.fail(path, "persistent native value needs a storage name");
            }
            for (position, companion) in value.companions.iter().enumerate() {
                let Some(container) = self.model.containers.get(*companion) else {
                    return self.fail(
                        format_args!("{path}.companions[{position}]"),
                        "native companion container is out of bounds",
                    );
                };
                // A class record property's companions are fields of the
                // same object (SIM-011).
                let shared = match (value.class_field, container.class_field) {
                    (Some((class, _)), Some((owner, _))) => class == owner,
                    (None, None) => true,
                    _ => false,
                };
                if container.activation != value.activation
                    || !shared
                    || container.receiver.is_some() != value.receiver.is_some()
                {
                    return self.fail(
                        format_args!("{path}.companions[{position}]"),
                        "native companion container must share its value's lifetime",
                    );
                }
            }
        }
        for (index, function) in self.model.funcs.iter().enumerate() {
            for (position, formal_index) in function.bound_native_refs.iter().enumerate() {
                if function
                    .formals
                    .get(*formal_index)
                    .is_none_or(|formal| formal.native_value.is_none() || !formal.is_ref())
                {
                    return self.fail(
                        format_args!("funcs[{index}].bound_native_refs[{position}]"),
                        "statically bound formal must be a native ref formal",
                    );
                }
            }
            for (formal_index, formal) in function.formals.iter().enumerate() {
                let Some(value) = formal.native_value else {
                    continue;
                };
                let path = format_args!("funcs[{index}].formals[{formal_index}]");
                if value >= self.model.native_values.len() {
                    return self.fail(path, "native formal storage is out of bounds");
                }
                // A `ref` native formal aliases the caller's value, so it
                // must name activation storage (SIM-008).
                if formal.is_ref() && !self.model.native_values[value].activation {
                    return self.fail(path, "ref native formal must bind activation storage");
                }
                if formal.fixed_array.is_some()
                    || formal.string
                    || formal.chandle
                    || formal.real
                    || formal.event
                    || formal.width != 0
                {
                    return self.fail(path, "native formal has a conflicting value ABI");
                }
                if formal.native_companions != self.model.native_values[value].companions {
                    return self.fail(
                        path,
                        "native formal companions differ from its value's companions",
                    );
                }
            }
        }
        Ok(())
    }

    /// A native value used here must be persistent, a formal of the function
    /// being validated or declared in an enclosing lexical scope.
    pub(super) fn validate_native_value_use(
        &self,
        index: usize,
        path: IrPath<'_>,
    ) -> ValidationResult {
        let Some(value) = self.model.native_values.get(index) else {
            return self.fail(path, "native value reference is out of bounds");
        };
        if let Some((class, _)) = value.class_field {
            if value.receiver.is_none() && !self.model.has_property_of(class) {
                return self.fail(
                    path,
                    "class record property is used outside the methods of its class",
                );
            }
        }
        // A statically bound `ref` formal has no value at run time.
        if value.activation
            && !self.function.get().is_some_and(|function| {
                function
                    .formals
                    .iter()
                    .enumerate()
                    .any(|(position, formal)| {
                        formal.native_value == Some(index)
                            && !function.bound_native_refs.contains(&position)
                    })
            })
            && !self
                .native_activations
                .borrow()
                .iter()
                // Most uses are of what the scopes nearest to them declare.
                .rev()
                .any(|scope| scope.contains(&index))
        {
            return self.fail(path, "native value is used outside its declaration scope");
        }
        Ok(())
    }

    /// The activation native values that `captures` hand to a callback
    /// frame. A shared subroutine record (SIM-010) is captured under its
    /// canonical capture name, and the callback binds that value to the
    /// declaring frame's record, so the callback body may use the value
    /// whole (a copy, a call operand) as the declaring scope does.
    pub(super) fn captured_native_values(
        &self,
        captures: &[IrCapture],
        path: IrPath<'_>,
    ) -> Result<HashSet<usize>, IrValidationError> {
        let mut values = HashSet::new();
        for (position, capture) in captures.iter().enumerate() {
            if capture.storage().kind() != StorageKind::Native {
                continue;
            }
            let value = match capture.initial().kind() {
                IrExprKind::LocalRead(name) => crate::sim::ir::shared_native_capture_index(name),
                _ => None,
            }
            .filter(|value| {
                self.model
                    .native_values
                    .get(*value)
                    .is_some_and(|value| value.activation)
            });
            let Some(value) = value else {
                return Err(IrValidationError::new(
                    format_args!("{path}.captures[{position}]"),
                    "a native capture must name a shared activation native value",
                ));
            };
            values.insert(value);
        }
        Ok(values)
    }

    /// Validate `body` with the native values `captures` bind in scope and
    /// `this` as in [`Self::with_receiver`].
    pub(super) fn with_captured_native_values(
        &self,
        captures: &[IrCapture],
        this: Option<Option<usize>>,
        path: IrPath<'_>,
        body: impl FnOnce() -> ValidationResult,
    ) -> ValidationResult {
        let values = self.captured_native_values(captures, path)?;
        self.native_activations.borrow_mut().push(values);
        let result = self.with_receiver(this, body);
        self.native_activations.borrow_mut().pop();
        result
    }

    /// Leaf values of a call-built native value: distinct paths selecting
    /// leaves whose scalar kind matches the value.
    pub(super) fn validate_native_leaf_values(
        &self,
        ty: usize,
        leaves: &[IrNativeLeafValue],
        formals: &[IrFormal],
        path: IrPath<'_>,
    ) -> ValidationResult {
        let Some(root) = self.model.native_types.get(ty) else {
            return self.fail(path, "native leaf operand type is out of bounds");
        };
        let mut seen = HashSet::new();
        for (index, leaf) in leaves.iter().enumerate() {
            let leaf_path = format_args!("{path}.leaves[{index}]");
            if !seen.insert(leaf.items.as_slice()) {
                return self.fail(leaf_path, "native leaf is initialized twice");
            }
            let matches = match (native_leaf_type(root, &leaf.items), &leaf.value) {
                (
                    Some(IrContainerElement::Packed { .. } | IrContainerElement::Real { .. }),
                    IrNativeLeafExpr::Packed(value) | IrNativeLeafExpr::Real(value),
                ) => {
                    self.validate_expr(value, formals, leaf_path)?;
                    true
                }
                (Some(IrContainerElement::String), IrNativeLeafExpr::String(value)) => {
                    value.validate(&self.model, self.string_return.get())?;
                    true
                }
                (Some(IrContainerElement::Chandle), IrNativeLeafExpr::Chandle(value))
                | (Some(IrContainerElement::Opaque { .. }), IrNativeLeafExpr::Chandle(value)) => {
                    value.validate(&self.model, formals, self.chandle_return.get())?;
                    true
                }
                _ => false,
            };
            if !matches {
                return self.fail(leaf_path, "native leaf value disagrees with its type");
            }
        }
        Ok(())
    }

    /// The item path of a value leaf must select a leaf of the declared type.
    /// Lexical scope is checked where the leaf is read or written, because
    /// accesses are model-level names resolved in the using frame.
    pub(super) fn validate_native_leaf(
        &self,
        value: usize,
        item_path: &[u32],
        ty: IrClassFieldType,
        path: IrPath<'_>,
    ) -> ValidationResult {
        let Some(storage) = self.model.native_values.get(value) else {
            return self.fail(path, "native value item references missing storage");
        };
        let Some(root) = self.model.native_types.get(storage.ty) else {
            return self.fail(path, "native value item references a missing type");
        };
        if item_path.is_empty()
            || !native_leaf_type(root, item_path).is_some_and(|leaf| leaf_matches(leaf, ty))
        {
            return self.fail(
                path,
                "native value item path does not select a leaf of that type",
            );
        }
        Ok(())
    }

    /// The item path of a container element leaf must select a leaf of the
    /// declared type inside the located element's record shape.
    pub(super) fn validate_element_leaf(
        &self,
        receiver: &IrChandleExpr,
        item_path: &[u32],
        ty: IrClassFieldType,
        path: IrPath<'_>,
    ) -> ValidationResult {
        let element = match receiver {
            IrChandleExpr::ContainerElement {
                container,
                indices,
                key,
                ..
            } => {
                let Some(storage) = self.model.container(*container) else {
                    return self.fail(path, "element item references a missing container");
                };
                let slot = IrValueSlot::Element {
                    indices: indices.clone(),
                    key: key.as_deref().cloned(),
                };
                // An event element is the handle leaf itself.
                if item_path.is_empty() && matches!(ty, IrClassFieldType::Chandle) {
                    let element = slot
                        .located_element(storage, self.string_return.get(), &self.model)
                        .map_err(|error| IrValidationError::new(path, error.to_string()))?;
                    if matches!(element, IrContainerElement::Event) {
                        return Ok(());
                    }
                }
                slot.element(storage, true, self.string_return.get(), &self.model)
                    .map_err(|error| IrValidationError::new(path, error.to_string()))?
            }
            IrChandleExpr::ItemElement { .. } => receiver
                .located_value(&self.model)
                .map_err(|error| IrValidationError::new(path, error.to_string()))?,
            _ => return self.fail(path, "element item requires a container element locator"),
        };
        let selected = matches!(receiver, IrChandleExpr::ItemElement { .. });
        if (item_path.is_empty() && !selected)
            || !native_leaf_type(element, item_path).is_some_and(|leaf| leaf_matches(leaf, ty))
        {
            return self.fail(
                path,
                "element item path does not select a leaf of that type",
            );
        }
        Ok(())
    }
}
