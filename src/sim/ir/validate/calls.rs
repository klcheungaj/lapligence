//! Calls.

use super::*;

impl Validator<'_> {
    pub(super) fn validate_call_expr(
        &self,
        call: &IrCallExpr,
        formals: &[IrFormal],
        path: IrPath<'_>,
    ) -> ValidationResult {
        self.validate_call_target(call.f, &call.args, formals, path, false)?;
        let callee = &self.model.funcs[call.f];
        if let Some(virtual_call) = &call.virtual_call {
            self.validate_virtual_call(call.f, virtual_call, formals, path)?;
            if call.receiver.is_some() {
                return self.fail(path, "virtual-interface call cannot carry a class receiver");
            }
        } else if callee.receiver_class.is_some() {
            let receiver = call
                .receiver
                .as_ref()
                .ok_or_else(|| IrValidationError::new(path, "class method call has no receiver"))?;
            receiver.validate(&self.model, formals, self.chandle_return.get())?;
        } else if call.receiver.is_some() {
            return self.fail(path, "non-method call cannot carry a receiver");
        }
        for (idx, arg) in call.args.iter().enumerate() {
            if let IrCallArg::OutTemp {
                init,
                writeback,
                storage_lhs,
                storage_read,
                selector_inits,
                ..
            } = arg
            {
                if let Some(init) = init {
                    self.validate_expr(init, formals, format_args!("{path}.args[{idx}].init"))?;
                }
                self.validate_lhs(
                    writeback,
                    formals,
                    format_args!("{path}.args[{idx}].writeback"),
                )?;
                if let Some(storage_lhs) = storage_lhs {
                    self.validate_lhs(
                        storage_lhs,
                        formals,
                        format_args!("{path}.args[{idx}].storage_lhs"),
                    )?;
                }
                if let Some(storage_read) = storage_read {
                    self.validate_expr(
                        storage_read,
                        formals,
                        format_args!("{path}.args[{idx}].storage_read"),
                    )?;
                }
                for (selector_idx, (_, width, signed, two_state, init)) in
                    selector_inits.iter().enumerate()
                {
                    if *width == 0 {
                        return self.fail(
                            format_args!("{path}.args[{idx}].selector_inits[{selector_idx}]"),
                            "selector initializer must be packed",
                        );
                    }
                    self.validate_width(
                        *width,
                        format_args!("{path}.args[{idx}].selector_inits[{selector_idx}].width"),
                    )?;
                    if *two_state && init.is_real() {
                        return self.fail(
                            format_args!("{path}.args[{idx}].selector_inits[{selector_idx}]"),
                            "two-state selector initializer cannot be real",
                        );
                    }
                    if init.width != *width || init.signed != *signed {
                        return self.fail(
                            format_args!("{path}.args[{idx}].selector_inits[{selector_idx}]"),
                            "selector initializer type disagrees with its capture",
                        );
                    }
                    self.validate_expr(
                        init,
                        formals,
                        format_args!("{path}.args[{idx}].selector_inits[{selector_idx}].init"),
                    )?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn validate_virtual_call(
        &self,
        function: usize,
        call: &crate::sim::ir::IrVirtualCall,
        formals: &[IrFormal],
        path: IrPath<'_>,
    ) -> ValidationResult {
        let interface = self
            .model
            .virtual_interfaces
            .get(call.interface)
            .ok_or_else(|| {
                IrValidationError::new(
                    path,
                    format!(
                        "virtual-interface descriptor {} is out of bounds",
                        call.interface
                    ),
                )
            })?;
        let method = interface.methods.get(call.method).ok_or_else(|| {
            IrValidationError::new(
                path,
                format!("virtual-interface method {} is out of bounds", call.method),
            )
        })?;
        if method.function != function {
            return self.fail(
                path,
                "virtual-interface method function disagrees with call target",
            );
        }
        call.receiver
            .validate(&self.model, formals, self.chandle_return.get())
    }

    pub(super) fn validate_call_target(
        &self,
        function: usize,
        args: &[IrCallArg],
        formals: &[IrFormal],
        path: IrPath<'_>,
        allow_object_return: bool,
    ) -> ValidationResult {
        let callee = self.model.funcs.get(function).ok_or_else(|| {
            IrValidationError::new(path, format!("function index {function} is out of bounds"))
        })?;
        if !allow_object_return && (callee.ret_chandle || callee.ret_string) {
            return self.fail(path, "non-integral subprogram requires its typed call path");
        }
        if args.len() != callee.formals.len() {
            return self.fail(
                path,
                format!(
                    "call has {} arguments for {} formals",
                    args.len(),
                    callee.formals.len()
                ),
            );
        }
        let parameter_order = callee
            .formals
            .iter()
            .enumerate()
            .filter(|(_, formal)| formal.is_address())
            .chain(
                callee
                    .formals
                    .iter()
                    .enumerate()
                    .filter(|(_, formal)| !formal.is_address()),
            );
        for (idx, (arg, (formal_index, formal))) in args.iter().zip(parameter_order).enumerate() {
            let arg_path = format_args!("{path}.args[{idx}]");
            // A formal the callee binds statically takes exactly the bound
            // marker, which no other formal accepts (SIM-008).
            if callee.bound_native_refs.contains(&formal_index)
                != matches!(arg, IrCallArg::NativeRefBound)
            {
                return self.fail(
                    arg_path,
                    "statically bound native ref formal and operand must match",
                );
            }
            if formal.fixed_array.is_some()
                && !matches!(arg, IrCallArg::FixedArray(_) | IrCallArg::FixedValue(_))
            {
                return self.fail(arg_path, "descriptor formal requires descriptor operand");
            }
            if formal.native_value.is_some()
                != (matches!(
                    arg,
                    IrCallArg::NativeValue(_)
                        | IrCallArg::NativeRefBound
                        | IrCallArg::NativeLeaves { .. }
                        | IrCallArg::NativeCall { .. }
                ) || matches!(
                    arg,
                    IrCallArg::ElementRef(reference)
                        if reference.kind == crate::sim::ir::IrElementRefKind::Record
                ))
            {
                return self.fail(arg_path, "native-value formal and operand must match");
            }
            if formal.container.is_some()
                != matches!(
                    arg,
                    IrCallArg::Container(_) | IrCallArg::ContainerValues { .. }
                )
            {
                return self.fail(arg_path, "container formal and operand must match");
            }
            if formal.real_array.is_some()
                != matches!(
                    arg,
                    IrCallArg::RealArray(_)
                        | IrCallArg::RealArrayValues(_)
                        | IrCallArg::RealArrayCall { .. }
                )
            {
                return self.fail(arg_path, "real-array formal and operand must match");
            }
            match arg {
                IrCallArg::RealArray(array) => {
                    self.validate_fixed_activation(*array, arg_path)?;
                    let expected = formal
                        .real_array
                        .and_then(|array| self.model.arrays.get(array));
                    let actual = self.model.arrays.get(*array);
                    if !actual.zip(expected).is_some_and(|(actual, expected)| {
                        actual.real
                            && expected.real
                            && actual.shortreal == expected.shortreal
                            && actual.total == expected.total
                    }) {
                        return self.fail(arg_path, "real-array operand shape mismatch");
                    }
                }
                IrCallArg::RealArrayCall { array, call } => {
                    let expected = formal
                        .real_array
                        .and_then(|array| self.model.arrays.get(array));
                    let result = self.model.arrays.get(*array);
                    if formal.is_address()
                        || !result.zip(expected).is_some_and(|(result, expected)| {
                            result.real
                                && result.activation
                                && result.shortreal == expected.shortreal
                                && result.total == expected.total
                        })
                        || !call.args.iter().any(
                            |argument| matches!(argument, IrCallArg::RealArray(index) if index == array),
                        )
                    {
                        return self.fail(arg_path, "real-array call operand requires an owned result");
                    }
                    self.fixed_activations
                        .borrow_mut()
                        .push(HashSet::from([*array]));
                    let valid = self.validate_stmt(&IrStmt::Call(call.clone()), formals, arg_path);
                    self.fixed_activations.borrow_mut().pop();
                    valid?;
                }
                IrCallArg::RealArrayValues(values) => {
                    let expected = formal
                        .real_array
                        .and_then(|array| self.model.arrays.get(array));
                    if formal.is_address()
                        || expected.is_none_or(|expected| expected.total != values.len() as u64)
                    {
                        return self.fail(
                            arg_path,
                            "real-array values require an input formal of the same size",
                        );
                    }
                    for (index, value) in values.iter().enumerate() {
                        let path = format_args!("{arg_path}.values[{index}]");
                        self.validate_expr(value, formals, path)?;
                        if !value.is_real() {
                            return self.fail(path, "real-array element value must be real");
                        }
                    }
                }
                IrCallArg::NativeCall { value, call } => {
                    let expected = formal
                        .native_value
                        .and_then(|value| self.model.native_values.get(value));
                    let result = self.model.native_values.get(*value);
                    if formal.is_address()
                        || result.is_none_or(|result| {
                            !result.activation || expected.is_none_or(|expected| expected.ty != result.ty)
                        })
                        || !call
                            .args
                            .iter()
                            .any(|argument| matches!(argument, IrCallArg::NativeValue(index) if index == value))
                    {
                        return self.fail(arg_path, "native call operand requires an owned result");
                    }
                    self.native_activations
                        .borrow_mut()
                        .push(HashSet::from([*value]));
                    let valid = self.validate_stmt(&IrStmt::Call(call.clone()), formals, arg_path);
                    self.native_activations.borrow_mut().pop();
                    valid?;
                }
                IrCallArg::NativeLeaves {
                    ty,
                    leaves,
                    containers,
                } => {
                    let expected = formal
                        .native_value
                        .and_then(|value| self.model.native_values.get(value));
                    if formal.is_address() || expected.is_none_or(|expected| expected.ty != *ty) {
                        return self.fail(arg_path, "native leaf operand requires an input formal");
                    }
                    if containers.len() != formal.native_companions.len()
                        || containers.iter().zip(&formal.native_companions).any(
                            |(actual, expected)| {
                                self.model.container(*actual).is_none_or(|actual| {
                                    !actual.same_storage_type(&self.model.containers[*expected])
                                })
                            },
                        )
                    {
                        return self.fail(arg_path, "native leaf operand container mismatch");
                    }
                    self.validate_native_leaf_values(*ty, leaves, formals, arg_path)?;
                }
                IrCallArg::ContainerValues { container, values } => {
                    let actual = self.model.container(*container);
                    let expected = formal
                        .container
                        .and_then(|container| self.model.container(container));
                    let Some((actual, expected)) = actual.zip(expected) else {
                        return self.fail(arg_path, "container argument type mismatch");
                    };
                    if formal.is_address()
                        || !actual.activation
                        || !actual.same_storage_type(expected)
                        || matches!(actual.kind, IrContainerKind::Associative { .. })
                        || !(actual.element.is_packed() || actual.element.is_real())
                    {
                        return self.fail(
                            arg_path,
                            "container values require a packed or real dynamic array or queue input",
                        );
                    }
                    for (index, value) in values.iter().enumerate() {
                        self.validate_expr(
                            value,
                            formals,
                            format_args!("{arg_path}.values[{index}]"),
                        )?;
                        if value.is_real() != actual.element.is_real() {
                            return self.fail(arg_path, "container value kind mismatch");
                        }
                    }
                }
                IrCallArg::Container(container) => {
                    let actual = self.model.container(*container);
                    let expected = formal
                        .container
                        .and_then(|container| self.model.container(container));
                    // A `ref` container formal is an alias bound per call.
                    if formal.is_ref() && !expected.is_some_and(|expected| expected.activation)
                        || !matches!((actual, expected), (Some(actual), Some(expected))
                            if actual.same_storage_type(expected))
                    {
                        return self.fail(arg_path, "container argument type mismatch");
                    }
                }
                IrCallArg::NativeRefBound => {
                    if !formal.is_ref() {
                        return self.fail(arg_path, "bound native operand requires a ref formal");
                    }
                }
                IrCallArg::NativeValue(value) => {
                    self.validate_native_value_use(*value, arg_path)?;
                    let expected = formal
                        .native_value
                        .and_then(|value| self.model.native_values.get(value));
                    if expected
                        .is_none_or(|expected| expected.ty != self.model.native_values[*value].ty)
                    {
                        return self.fail(arg_path, "native argument type mismatch");
                    }
                    let actual = &self.model.native_values[*value].companions;
                    if actual.len() != formal.native_companions.len()
                        || actual
                            .iter()
                            .zip(&formal.native_companions)
                            .any(|(actual, expected)| {
                                !self.model.containers[*actual]
                                    .same_storage_type(&self.model.containers[*expected])
                            })
                    {
                        return self.fail(arg_path, "native argument companion mismatch");
                    }
                }
                IrCallArg::FixedValue(value) => {
                    let bits = self.validate_fixed_value(value, formals, arg_path)?;
                    let expected = formal
                        .fixed_array
                        .and_then(|array| self.model.arrays.get(array))
                        .ok_or_else(|| {
                            IrValidationError::new(
                                arg_path,
                                "fixed operand requires descriptor formal",
                            )
                        })?;
                    let formal_bits = expected.total * u64::from(expected.elem_width);
                    // A stream may be shorter than its formal (it is left-
                    // justified and zero-filled); runtime parts count as zero.
                    let fits = if matches!(value.as_ref(), IrFixedValue::Stream { .. }) {
                        bits <= formal_bits
                    } else {
                        bits == formal_bits
                    };
                    if !fits
                        || (formal.is_ref() && !matches!(value.as_ref(), IrFixedValue::Array(_)))
                    {
                        return self.fail(
                            arg_path,
                            "fixed argument shape or reference identity mismatch",
                        );
                    }
                }
                IrCallArg::FixedArray(array) => {
                    self.validate_fixed_activation(*array, arg_path)?;
                    let actual = self.model.arrays.get(*array).ok_or_else(|| {
                        IrValidationError::new(arg_path, "invalid descriptor argument")
                    })?;
                    let expected = formal
                        .fixed_array
                        .and_then(|array| self.model.arrays.get(array))
                        .ok_or_else(|| {
                            IrValidationError::new(
                                arg_path,
                                "descriptor argument requires descriptor formal",
                            )
                        })?;
                    if !actual.sparse()
                        || actual.total != expected.total
                        || actual.elem_width != expected.elem_width
                        || actual
                            .dims
                            .iter()
                            .map(|(l, r)| l.abs_diff(*r))
                            .ne(expected.dims.iter().map(|(l, r)| l.abs_diff(*r)))
                    {
                        return self.fail(arg_path, "descriptor argument shape mismatch");
                    }
                }

                IrCallArg::Val(_) if formal.is_address() => {
                    return self.fail(arg_path, "address formal requires an address argument");
                }
                IrCallArg::Val(_) if formal.event => {
                    return self.fail(arg_path, "event formal requires an event argument");
                }
                IrCallArg::Val(expr) => {
                    if formal.chandle {
                        return self
                            .fail(arg_path, "chandle formal requires a typed pointer value");
                    }
                    self.validate_expr(expr, formals, arg_path)?;
                    if formal.real != expr.is_real()
                        || expr.width != formal.width
                        || expr.signed != formal.signed
                    {
                        return self
                            .fail(arg_path, "input argument type disagrees with its formal");
                    }
                }
                IrCallArg::StringVal(value) => {
                    if formal.string && !formal.is_address() {
                        value.validate(&self.model, self.string_return.get())?;
                    } else {
                        return self.fail(arg_path, "string value requires a string input formal");
                    }
                }
                IrCallArg::StringOutAddr(addr) => {
                    if !formal.string || !formal.is_out || formal.is_ref() {
                        return self.fail(arg_path, "string address requires output/inout formal");
                    }
                    if addr.is_empty() {
                        return self.fail(arg_path, "string output address must not be empty");
                    }
                }
                IrCallArg::StringRefAddr {
                    addr, const_ref, ..
                } => {
                    if !formal.string || !formal.is_ref() {
                        return self
                            .fail(arg_path, "string reference requires a string ref formal");
                    }
                    if addr.is_empty() || (*const_ref && !formal.const_ref) {
                        return self.fail(arg_path, "invalid string reference descriptor");
                    }
                }
                IrCallArg::ElementRef(reference) => {
                    use crate::sim::ir::{
                        IrAssocKey, IrContainerKind, IrElementRefKind, IrElementRoot,
                        IrElementStep, IrLeafTarget, IrRefCompanion,
                    };
                    let matches_formal = match reference.kind {
                        IrElementRefKind::String => formal.string,
                        IrElementRefKind::Handle => formal.chandle,
                        IrElementRefKind::Real { shortreal } => {
                            formal.real && formal.shortreal == shortreal
                        }
                        IrElementRefKind::Record => {
                            formal.native_value.is_some()
                                && formal.native_companions.len() == reference.companions.len()
                                && reference.companions.iter().all(|companion| {
                                    let created = |index: usize| {
                                        self.model.container(index).is_some_and(|container| {
                                            container.activation
                                                && !matches!(
                                                    container.kind,
                                                    IrContainerKind::Associative { .. }
                                                )
                                        })
                                    };
                                    match companion {
                                        // A mirror copies any member kind.
                                        IrRefCompanion::Mirror { container, items } => {
                                            !items.is_empty()
                                                && self
                                                    .model
                                                    .container(*container)
                                                    .is_some_and(|container| container.activation)
                                        }
                                        IrRefCompanion::Root {
                                            choices,
                                            unselected,
                                        } => {
                                            let runs = reference
                                                .steps
                                                .iter()
                                                .filter(|step| {
                                                    matches!(step, IrElementStep::Position(_))
                                                })
                                                .count();
                                            matches!(reference.root, IrElementRoot::Value(_))
                                                && !choices.is_empty()
                                                && (runs == 0) == unselected.is_none()
                                                && (runs > 0 || choices.len() == 1)
                                                && unselected.is_none_or(created)
                                                && choices.iter().all(|(positions, container)| {
                                                    positions.len() == runs
                                                        && self
                                                            .model
                                                            .container(*container)
                                                            .is_some()
                                                })
                                        }
                                    }
                                })
                        }
                        IrElementRefKind::Packed {
                            width,
                            signed,
                            two_state,
                        } => {
                            !formal.string
                                && !formal.chandle
                                && !formal.real
                                && formal.native_value.is_none()
                                && (formal.width, formal.signed, formal.two_state)
                                    == (width, signed, two_state)
                        }
                    };
                    if reference.observed
                        && !matches!(
                            (&reference.root, &reference.kind),
                            (IrElementRoot::Value(_), IrElementRefKind::Packed { .. })
                        )
                    {
                        return self.fail(
                            arg_path,
                            "only a packed member of a record value is an observed reference",
                        );
                    }
                    if !matches_formal
                        || !formal.is_ref()
                        || (reference.const_ref && !formal.const_ref)
                    {
                        return self
                            .fail(arg_path, "element reference requires a matching ref formal");
                    }
                    match &reference.root {
                        IrElementRoot::Element {
                            container,
                            index,
                            key,
                        } => {
                            let Some(container) = self.model.container(*container) else {
                                return self.fail(
                                    arg_path,
                                    "element reference container is out of bounds",
                                );
                            };
                            let string_key = matches!(
                                container.kind,
                                IrContainerKind::Associative {
                                    key: IrAssocKey::String
                                }
                            );
                            if string_key != key.is_some() || string_key == index.is_some() {
                                return self
                                    .fail(arg_path, "element reference has no matching selector");
                            }
                        }
                        IrElementRoot::Value(value) => {
                            let Some(storage) = self.model.native_values.get(*value) else {
                                return self
                                    .fail(arg_path, "element reference value is out of bounds");
                            };
                            if reference.observed
                                && !(storage.marker && storage.class_field.is_some())
                            {
                                return self.fail(
                                    arg_path,
                                    "observed element reference names no observed record property",
                                );
                            }
                        }
                        IrElementRoot::Leaves { leaves, .. } => {
                            let packed = matches!(
                                reference.kind,
                                IrElementRefKind::Packed { .. } | IrElementRefKind::Real { .. }
                            );
                            let matches_kind = !matches!(reference.kind, IrElementRefKind::Record)
                                && !leaves.is_empty()
                                && reference.steps.is_empty()
                                && leaves.iter().all(|(_, leaf)| {
                                    matches!(leaf, IrLeafTarget::Packed { .. }) == packed
                                });
                            if !matches_kind {
                                return self.fail(
                                    arg_path,
                                    "selected leaf reference does not match its leaves",
                                );
                            }
                        }
                    }
                }
                IrCallArg::ChandleVal(value) => {
                    if formal.chandle && !formal.is_address() {
                        value
                            .validate(&self.model, formals, self.chandle_return.get())
                            .map_err(|error| IrValidationError::new(arg_path, error.to_string()))?;
                    } else {
                        return self.fail(arg_path, "typed chandle value requires an input formal");
                    }
                }
                IrCallArg::EventVal(event) => {
                    if !formal.event || formal.is_address() {
                        return self.fail(arg_path, "event value requires an input event formal");
                    }
                    self.validate_event_ref(event, formals, arg_path)?;
                }
                IrCallArg::EventAddr(event) => {
                    if !formal.event || !formal.is_address() {
                        return self.fail(
                            arg_path,
                            "event address requires an output, inout or ref event formal",
                        );
                    }
                    if matches!(event, IrEventRef::Null | IrEventRef::Handle(_)) {
                        return self.fail(arg_path, "event address requires handle storage");
                    }
                    self.validate_event_ref(event, formals, arg_path)?;
                }
                IrCallArg::EventSlot(address) => {
                    if !formal.event || !formal.is_address() || address.is_empty() {
                        return self.fail(arg_path, "event slot requires an address event formal");
                    }
                }
                IrCallArg::ChandleAddr(addr) => {
                    if !formal.chandle || !formal.is_out || formal.is_ref() {
                        return self.fail(arg_path, "typed chandle address requires output/inout");
                    }
                    if addr.is_empty() {
                        return self.fail(arg_path, "chandle output address must not be empty");
                    }
                }
                IrCallArg::ChandleRefAddr(addr) => {
                    if !formal.chandle || !formal.is_ref() {
                        return self.fail(arg_path, "typed chandle reference requires ref formal");
                    }
                    if addr.is_empty() {
                        return self.fail(arg_path, "chandle reference address must not be empty");
                    }
                }
                IrCallArg::RefAddr {
                    addr,
                    width,
                    signed,
                    two_state,
                    const_ref,
                    lhs,
                    read,
                    ..
                } => {
                    if !formal.is_ref() {
                        return self
                            .fail(arg_path, "output/inout formal requires an output address");
                    }
                    if formal.real {
                        self.validate_real_ref_actual(
                            lhs, read, *width, *const_ref, formal, formals, arg_path,
                        )?;
                        continue;
                    }
                    if addr.is_empty() {
                        return self.fail(arg_path, "reference address must not be empty");
                    }
                    if *width != formal.width
                        || *signed != formal.signed
                        || *two_state != formal.two_state
                    {
                        return self.fail(
                            arg_path,
                            "reference argument type disagrees with its formal",
                        );
                    }
                    if *const_ref && !formal.const_ref {
                        return self.fail(
                            arg_path,
                            "const reference cannot bind to a writable ref formal",
                        );
                    }
                    self.validate_ref_actual_lhs(
                        lhs,
                        formals,
                        format_args!("{arg_path}.lhs"),
                        formal.const_ref,
                    )?;
                    self.validate_expr(read, formals, format_args!("{arg_path}.read"))?;
                    if read.width != *width || read.signed != *signed {
                        return self.fail(
                            format_args!("{arg_path}.read"),
                            "reference read type disagrees with its descriptor",
                        );
                    }
                }
                IrCallArg::OutAddr(_) | IrCallArg::OutTemp { .. } if formal.is_ref() => {
                    return self.fail(arg_path, "ref formal requires a reference descriptor");
                }
                IrCallArg::OutAddr(_) | IrCallArg::OutTemp { .. } if !formal.is_address() => {
                    return self.fail(arg_path, "input formal requires a value argument");
                }
                IrCallArg::OutTemp {
                    storage_addr: Some(addr),
                    ..
                } if addr.is_empty() => {
                    return self.fail(
                        arg_path,
                        "persistent output storage address must not be empty",
                    );
                }
                IrCallArg::OutTemp {
                    init: Some(init), ..
                } => {
                    if formal.real != init.is_real()
                        || init.width != formal.width
                        || init.signed != formal.signed
                    {
                        return self.fail(
                            format_args!("{arg_path}.init"),
                            "output/inout temp initializer type disagrees with its formal",
                        );
                    }
                }
                IrCallArg::StringOutTemp {
                    name,
                    init,
                    writeback,
                    storage_addr,
                    storage_read,
                } => {
                    if !formal.string || !formal.is_out || formal.is_ref() {
                        return self.fail(arg_path, "string temp requires output/inout formal");
                    }
                    if name.is_empty() || writeback.is_empty() {
                        return self.fail(arg_path, "string output temp has empty storage");
                    }
                    if let Some(init) = init {
                        init.validate(&self.model, self.string_return.get())?;
                    }
                    if let Some(addr) = storage_addr {
                        if addr.is_empty() {
                            return self
                                .fail(arg_path, "string persistent storage address is empty");
                        }
                    }
                    if let Some(read) = storage_read {
                        read.validate(&self.model, self.string_return.get())?;
                    }
                }
                IrCallArg::OutAddr(_) | IrCallArg::OutTemp { init: None, .. } => {}
            }
        }
        Ok(())
    }

    /// A real reference operand names one real storage cell: a real signal,
    /// real local/formal storage, a whole real array element, or a forwarded
    /// real reference formal of the enclosing function.
    #[allow(clippy::too_many_arguments)]
    fn validate_real_ref_actual(
        &self,
        lhs: &IrLhs,
        read: &IrExpr,
        width: u32,
        const_ref: bool,
        formal: &IrFormal,
        formals: &[IrFormal],
        path: IrPath<'_>,
    ) -> ValidationResult {
        if width != 0 || !read.is_real() {
            return self.fail(path, "real reference operand must carry a real value");
        }
        if const_ref && !formal.const_ref {
            return self.fail(path, "const reference cannot bind to a writable ref formal");
        }
        let real_storage = match lhs {
            IrLhs::Whole(signal) => self
                .model
                .signals
                .get(*signal)
                .is_some_and(|signal| matches!(signal.ty, IrType::Real { .. })),
            IrLhs::WholeRef { width: 0, .. } => true,
            IrLhs::ArrayElem {
                arr,
                elem_sel: IrElemSel::Whole,
                ..
            } => self.model.arrays.get(*arr).is_some_and(|array| array.real),
            IrLhs::Ref {
                addr,
                width: 0,
                bit: None,
                const_ref: actual_const,
                ..
            } => {
                if *actual_const && !formal.const_ref {
                    return self.fail(path, "const reference cannot bind to a writable ref formal");
                }
                // A const real reference is not an assignment target, so it is
                // checked here rather than through `validate_lhs`.
                return match super::lvalues::real_ref_formal(formals, addr) {
                    Some(_) => self.validate_expr(read, formals, format_args!("{path}.read")),
                    None => self.fail(path, "forwarded real reference names no real ref formal"),
                };
            }
            _ => false,
        };
        if !real_storage {
            return self.fail(
                path,
                "real reference operand requires real variable storage",
            );
        }
        self.validate_lhs(lhs, formals, format_args!("{path}.lhs"))?;
        self.validate_expr(read, formals, format_args!("{path}.read"))
    }

    fn validate_ref_actual_lhs(
        &self,
        lhs: &IrLhs,
        formals: &[IrFormal],
        path: IrPath<'_>,
        allow_const: bool,
    ) -> ValidationResult {
        match lhs {
            IrLhs::PackedSelect { target, steps, .. } => {
                self.validate_ref_actual_lhs(
                    target,
                    formals,
                    format_args!("{path}.target"),
                    allow_const,
                )?;
                if self.lhs_packed_width(target).is_none() {
                    return self.fail(path, "reference view requires packed backing storage");
                }
                self.validate_elem_sel(&IrElemSel::PackedChain(steps.clone()), formals, path)
            }
            IrLhs::Ref {
                addr,
                width,
                bit,
                const_ref,
                ..
            } => {
                if *const_ref && !allow_const {
                    return self.fail(path, "const reference cannot bind to a writable ref formal");
                }
                if bit.is_some() {
                    return self.fail(path, "packed bit selects cannot be passed by reference");
                }
                if addr.is_empty() {
                    return self.fail(path, "reference descriptor address must not be empty");
                }
                self.validate_width(*width, path)
            }
            _ => self.validate_lhs(lhs, formals, path),
        }
    }
}
