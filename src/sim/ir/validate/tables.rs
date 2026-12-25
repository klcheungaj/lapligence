//! Tables.

use super::*;

impl Validator<'_> {
    pub(super) fn validate(&self) -> ValidationResult {
        // Only the code of a method has a `this`.
        self.model.receiver.set(Some(None));
        self.validate_tables()?;
        self.validate_container_scope(format_args!("model"))
    }

    /// The `this` of a table entry used by the code of `function`. The users
    /// of an entry without one are not known: a fork branch of a method uses
    /// it with the `this` it captured.
    fn set_table_receiver(&self, function: Option<&IrFunc>) {
        self.model
            .receiver
            .set(function.map(|function| function.receiver_class));
    }

    /// Validate code whose `this` is `this` (see [`CheckedModel`]).
    pub(super) fn with_receiver(
        &self,
        this: Option<Option<usize>>,
        check: impl FnOnce() -> ValidationResult,
    ) -> ValidationResult {
        let saved = self.model.receiver.replace(this);
        let result = check();
        self.model.receiver.set(saved);
        result
    }

    /// The checks so far named no class property container that their code
    /// cannot reach.
    /// Width of the one packed variable or array element a constant redrive
    /// writes.
    fn redrive_cell_width(&self, targets: &[crate::sim::ir::IrRedriveTarget]) -> Option<u32> {
        match targets {
            [crate::sim::ir::IrRedriveTarget::Signal(target)] => {
                match self.model.signals.get(*target)?.ty {
                    crate::sim::ir::IrType::Packed { width, .. } => Some(width),
                    crate::sim::ir::IrType::Real { .. } => None,
                }
            }
            [crate::sim::ir::IrRedriveTarget::Element(array, _)] => {
                Some(self.model.arrays.get(*array)?.elem_width)
            }
            _ => None,
        }
    }

    pub(super) fn validate_container_scope(&self, path: IrPath<'_>) -> ValidationResult {
        match self.model.unreachable_container.take() {
            Some(container) => self.fail(
                path,
                format!(
                    "class property container {container} is used outside the methods of its class"
                ),
            ),
            None => Ok(()),
        }
    }

    /// Every randomize feed function is a method with the site formal and
    /// feeds a problem of its own; every site names a fed problem.
    fn validate_rand_feeds(&self) -> ValidationResult {
        let mut fed = HashSet::new();
        for (idx, function) in self.model.funcs.iter().enumerate() {
            let Some(problem) = function.rand_feed else {
                continue;
            };
            // A shared feed is a method of the randomized class; a feed
            // lowered in its caller's scope takes the caller's `this`, if any.
            if problem >= self.model.rand_problems.len()
                || function.receiver_class.is_none() && function.caller_frame.is_none()
                || function.ret.is_some()
                || function.formals != IrFormal::rand_feed_formals()
                || !fed.insert(problem)
            {
                return self.fail(
                    format_args!("funcs[{idx}].rand_feed"),
                    "a randomize feed function must be a void method with the site index and status formals that feeds a problem of its own",
                );
            }
            if let Some(frame) = &function.caller_frame {
                self.validate_caller_frame(idx, frame)?;
            }
        }
        for (idx, function) in self.model.funcs.iter().enumerate() {
            if function.caller_frame.is_some() && function.rand_feed.is_none() {
                return self.fail(
                    format_args!("funcs[{idx}].caller_frame"),
                    "only a randomize feed function is lowered in its caller's scope",
                );
            }
        }
        for (idx, site) in self.model.rand_sites.iter().enumerate() {
            if !fed.contains(&site.problem) || site.name.contains('\0') || site.site.contains('\0')
            {
                return self.fail(
                    format_args!("rand_sites[{idx}]"),
                    "a randomize site must name a problem that a feed function feeds",
                );
            }
        }
        Ok(())
    }

    /// The captures of a feed lowered in its caller's scope: borrowed
    /// automatic storage in dense slots, each named as the caller's code
    /// names it (see [`crate::sim::ir::IrCallerFrame`]).
    fn validate_caller_frame(
        &self,
        idx: usize,
        frame: &crate::sim::ir::IrCallerFrame,
    ) -> ValidationResult {
        let formals = match frame.formals() {
            Some(caller) if caller == idx => {
                return self.fail(
                    format_args!("funcs[{idx}].caller_frame.formals"),
                    "a feed does not name its own formals as its caller's",
                )
            }
            Some(caller) => match self.model.funcs.get(caller) {
                Some(function) => function.formals.as_slice(),
                None => {
                    return self.fail(
                        format_args!("funcs[{idx}].caller_frame.formals"),
                        "caller function is out of bounds",
                    )
                }
            },
            None => &[],
        };
        let mut frames = HashSet::new();
        for (slot, capture) in frame.captures().iter().enumerate() {
            let path = format_args!("funcs[{idx}].caller_frame.captures[{slot}]");
            let storage = capture.storage();
            frames.insert(storage.frame());
            let named = match (storage.kind(), capture.initial().kind()) {
                (StorageKind::Opaque, IrExprKind::FormalRead(index)) => {
                    formals.get(*index).is_some_and(IrFormal::is_address)
                }
                (StorageKind::Container, IrExprKind::LocalRead(name)) => self
                    .model
                    .containers
                    .iter()
                    .enumerate()
                    .any(|(index, container)| {
                        container.activation
                            && crate::sim::ir::shared_container_capture_name(index) == *name
                    }),
                (StorageKind::Array, IrExprKind::LocalRead(name)) => {
                    self.model.arrays.iter().enumerate().any(|(index, array)| {
                        array.activation && crate::sim::ir::fixed_array_capture_name(index) == *name
                    })
                }
                (StorageKind::Native, IrExprKind::LocalRead(name)) => {
                    crate::sim::ir::shared_native_capture_index(name).is_some_and(|value| {
                        self.model
                            .native_values
                            .get(value)
                            .is_some_and(|value| value.activation)
                    })
                }
                (
                    StorageKind::Packed
                    | StorageKind::Real
                    | StorageKind::String
                    | StorageKind::Opaque,
                    IrExprKind::LocalRead(name),
                ) => !name.is_empty(),
                _ => false,
            };
            if !named
                || storage.ownership() != StorageOwnership::Borrowed
                || storage.lifetime() != StorageLifetime::Automatic
                || storage.slot() as usize != slot
                || frames.len() != 1
                || matches!(storage.kind(), StorageKind::Packed | StorageKind::Real)
                    && (storage.kind() == StorageKind::Real) != (capture.initial().width == 0)
            {
                return self.fail(
                    path,
                    "a caller-frame capture borrows automatic caller storage, in its own slot of one frame, named as the caller names it",
                );
            }
        }
        Ok(())
    }

    fn validate_tables(&self) -> ValidationResult {
        if self.model.precision_fs == 0 {
            return self.fail("precision_fs", "scheduler precision must be non-zero");
        }

        self.validate_symbols()?;

        for (idx, table) in self.model.udp_tables.iter().enumerate() {
            self.validate_udp_table(table, format_args!("udp_tables[{idx}]"))?;
        }

        self.validate_module_paths()?;
        self.validate_switch_network()?;
        self.validate_timing_checks()?;

        for (idx, problem) in self.model.rand_problems.iter().enumerate() {
            problem.validate(format_args!("rand_problems[{idx}]"))?;
        }
        self.validate_rand_feeds()?;

        self.validate_free_variables()?;
        self.validate_clocking_history()?;

        for (idx, group) in self.model.covergroups.iter().enumerate() {
            if let Err(detail) = group.validate(self.model.coverage_types.len()) {
                return self.fail(format_args!("covergroups[{idx}]"), detail);
            }
            // The Postponed flush calls the strobe sample method with only
            // its receiver.
            if group.strobe.is_some_and(|function| {
                self.model
                    .funcs
                    .get(function)
                    .is_none_or(|function| !function.formals.is_empty())
            }) {
                return self.fail(
                    format_args!("covergroups[{idx}].strobe"),
                    "strobe sample method is not a formal-free method",
                );
            }
        }

        if let Some(table) = &self.model.assertion_coverage {
            if let Err(detail) = table.validate() {
                return self.fail("assertion_coverage", detail);
            }
            if table.items.iter().any(|item| {
                item.code
                    .is_some_and(|code| code as usize >= self.model.vpi_code.len())
            }) {
                return self.fail(
                    "assertion_coverage",
                    "an assertion item names an unknown expression object",
                );
            }
            for fsm in &table.fsms {
                for part in &fsm.parts {
                    let fits = self.model.signals.get(part.signal).is_some_and(|signal| {
                        matches!(signal.ty, IrType::Packed { width, .. }
                            if part.lsb.checked_add(part.width).is_some_and(|end| end <= width))
                    });
                    if !fits {
                        return self.fail(
                            "assertion_coverage",
                            format!(
                                "FSM `{}` reads outside the packed storage of signal {}",
                                fsm.full_name, part.signal
                            ),
                        );
                    }
                }
            }
        }

        for (idx, object) in self.model.vpi_objects.iter().enumerate() {
            let path = format_args!("vpi_objects[{idx}]");
            if object.full_name.is_empty() || (object.name.is_empty() && !object.unnamed) {
                return self.fail(path, "VPI object names must be non-empty");
            }
            if object.full_name.contains('\0')
                || object.name.contains('\0')
                || object
                    .definition_name
                    .as_deref()
                    .is_some_and(|name| name.contains('\0'))
                || object
                    .file
                    .as_deref()
                    .is_some_and(|file| file.contains('\0'))
            {
                return self.fail(path, "VPI object metadata must not contain NUL bytes");
            }
            if object.signal.is_some() && object.array.is_some() {
                return self.fail(
                    path,
                    "VPI object cannot reference both signal and array storage",
                );
            }
            if object.fixed_cell
                && !object
                    .array
                    .and_then(|array| self.model.arrays.get(array))
                    .is_some_and(|array| array.total == 1 && array.sparse())
            {
                return self.fail(path, "VPI fixed cell must name a one-cell descriptor array");
            }
            if object
                .typespec
                .is_some_and(|typespec| typespec >= self.model.vpi_typespecs.len())
            {
                return self.fail(path, "VPI object references an out-of-bounds typespec");
            }
            match object.kind {
                kind if kind.is_scope() => {
                    if object.signal.is_some() || object.array.is_some() {
                        return self.fail(path, "VPI scope cannot reference value storage");
                    }
                }
                IrVpiObjectKind::Record => {
                    if object.signal.is_some() || object.array.is_some() {
                        return self.fail(path, "VPI record members keep their own storage");
                    }
                }
                IrVpiObjectKind::NamedEvent => {
                    if object.signal.is_some() || object.array.is_some() {
                        return self.fail(path, "VPI named event has no value storage");
                    }
                    if object
                        .event
                        .is_none_or(|event| event >= self.model.events.len())
                    {
                        return self.fail(path, "VPI named event references no IR event");
                    }
                }
                IrVpiObjectKind::NamedEventArray => {
                    if object.signal.is_some() || object.array.is_some() {
                        return self.fail(path, "VPI named event array has no value storage");
                    }
                    let declared = object
                        .event
                        .and_then(|event| self.model.events.get(event))
                        .is_some_and(|event| event.is_array());
                    let stored = match object.storage {
                        Some(crate::sim::ir::IrVpiStorage::Container(index)) => self
                            .model
                            .containers
                            .get(index)
                            .is_some_and(|container| container.element.is_event()),
                        _ => false,
                    };
                    if declared == stored || object.dims.is_empty() {
                        return self.fail(
                            path,
                            "VPI named event array names neither its declared elements nor \
                             their container",
                        );
                    }
                }
                IrVpiObjectKind::Process
                | IrVpiObjectKind::ContAssign
                | IrVpiObjectKind::Primitive
                | IrVpiObjectKind::InstanceArray
                | IrVpiObjectKind::Modport
                | IrVpiObjectKind::ModPath
                | IrVpiObjectKind::Tchk
                | IrVpiObjectKind::ClockingIoDecl
                | IrVpiObjectKind::GenScopeArray
                | IrVpiObjectKind::GenVar
                | IrVpiObjectKind::IoDecl
                | IrVpiObjectKind::DefParam => {
                    if object.signal.is_some() || object.array.is_some() {
                        return self.fail(path, "VPI structure object has no own storage");
                    }
                }
                IrVpiObjectKind::Parameter | IrVpiObjectKind::Port | IrVpiObjectKind::Attribute => {
                    if object.signal.is_some() || object.array.is_some() {
                        return self
                            .fail(path, "VPI parameter, port or attribute has no own storage");
                    }
                    if object.kind != IrVpiObjectKind::Port && object.constant.is_none() {
                        return self.fail(path, "VPI parameter or attribute is missing its value");
                    }
                }
                IrVpiObjectKind::Dynamic => {
                    if object.signal.is_some() || object.array.is_some() {
                        return self.fail(path, "VPI dynamic object keeps its own storage");
                    }
                    let storage = match object.storage {
                        Some(crate::sim::ir::IrVpiStorage::Object(index)) => {
                            index < self.model.objects.len()
                        }
                        Some(crate::sim::ir::IrVpiStorage::Container(index)) => {
                            index < self.model.containers.len()
                        }
                        None => false,
                    };
                    if !storage
                        || object
                            .shape
                            .is_none_or(|shape| shape >= self.model.vpi_dynamic.shapes.len())
                    {
                        return self.fail(path, "VPI dynamic object has no valid storage or shape");
                    }
                }
                IrVpiObjectKind::RegArray if !object.cells.is_empty() => {
                    // An array member of a structure kept as leaf cells:
                    // one packed or real signal per cell of its ranges.
                    let cells = object.dims.iter().try_fold(1u64, |total, (left, right)| {
                        total.checked_mul(left.abs_diff(*right).checked_add(1)?)
                    });
                    if object.array.is_some()
                        || object.signal.is_some()
                        || !object.member
                        || cells != Some(object.cells.len() as u64)
                    {
                        return self.fail(path, "VPI cell array disagrees with its ranges");
                    }
                    for signal in &object.cells {
                        let Some(storage) = self.model.signals.get(*signal) else {
                            return self.fail(
                                path,
                                "VPI cell array references an out-of-bounds IR signal",
                            );
                        };
                        if matches!(storage.ty, crate::sim::ir::IrType::Real { .. }) != object.real
                        {
                            return self.fail(
                                path,
                                "VPI cell array element type disagrees with its storage",
                            );
                        }
                    }
                    if !object.real {
                        self.validate_width(object.width, format_args!("{path}.width"))?;
                    }
                }
                IrVpiObjectKind::RegArray | IrVpiObjectKind::NetArray => {
                    let Some(array) = object.array else {
                        return self.fail(path, "VPI array is missing array storage");
                    };
                    if array >= self.model.arrays.len() {
                        return self.fail(path, "VPI array references an out-of-bounds IR array");
                    }
                    if object.signal.is_some() {
                        return self.fail(path, "VPI array cannot reference signal storage");
                    }
                    let storage = &self.model.arrays[array];
                    if object.real != storage.real || object.width != storage.elem_width {
                        return self
                            .fail(path, "VPI array element type disagrees with its storage");
                    }
                    if object.real {
                        if object.width != 0 {
                            return self.fail(path, "real VPI array elements must use zero width");
                        }
                    } else {
                        self.validate_width(object.width, format_args!("{path}.width"))?;
                    }
                }
                _ if object.fixed_cell => {
                    self.validate_width(object.width, format_args!("{path}.width"))?;
                }
                _ => {
                    let Some(signal) = object.signal else {
                        return self.fail(path, "VPI value object is missing signal storage");
                    };
                    if signal >= self.model.signals.len() {
                        return self.fail(path, "VPI object references an out-of-bounds IR signal");
                    }
                    if object.array.is_some() {
                        return self.fail(path, "VPI value object cannot reference array storage");
                    }
                    if !object.real {
                        self.validate_width(object.width, format_args!("{path}.width"))?;
                    }
                }
            }
        }

        self.model.vpi_dynamic.validate(&self.model)?;

        // Typespecs refer only to earlier entries, so the table has no cycle.
        for (idx, typespec) in self.model.vpi_typespecs.iter().enumerate() {
            let path = format_args!("vpi_typespecs[{idx}]");
            let references = [typespec.alias, typespec.element, typespec.base]
                .into_iter()
                .flatten()
                .chain(typespec.members.iter().map(|member| member.typespec));
            if references.into_iter().any(|reference| reference >= idx) {
                return self.fail(path, "VPI typespec references a later or its own entry");
            }
            let named = |text: &str| !text.is_empty() && !text.contains('\0');
            if typespec.name.as_deref().is_some_and(|name| !named(name))
                || typespec.members.iter().any(|member| !named(&member.name))
                || typespec
                    .enum_consts
                    .iter()
                    .any(|(name, digits)| !named(name) || !named(digits))
            {
                return self.fail(path, "VPI typespec names must be non-empty and NUL-free");
            }
        }

        // Expression and statement objects: children follow their parent,
        // so the table is a forest the runtime walks without cycles.
        let codes = self.model.vpi_code.len();
        let objects = self.model.vpi_objects.len();
        for (idx, code) in self.model.vpi_code.iter().enumerate() {
            let path = format_args!("vpi_code[{idx}]");
            let first = code.first as usize;
            if code.count > 0 && (first <= idx || first + code.count as usize > codes) {
                return self.fail(path, "VPI code children must follow their parent in bounds");
            }
            if code.object.is_some_and(|object| object >= objects)
                || code.scope.is_some_and(|scope| scope >= objects)
                || code
                    .typespec
                    .is_some_and(|typespec| typespec >= self.model.vpi_typespecs.len())
                || code
                    .file
                    .is_some_and(|file| file as usize >= self.model.vpi_code_files.len())
            {
                return self.fail(path, "VPI code references an out-of-bounds table entry");
            }
            if code.flags & crate::sim::ir::IrVpiCode::ALIAS != 0 && code.object.is_none() {
                return self.fail(path, "VPI code alias names no catalog object");
            }
            if code.text.as_deref().is_some_and(|text| text.contains('\0')) {
                return self.fail(path, "VPI code text must not contain NUL bytes");
            }
        }
        let code_in_bounds = |code: Option<u32>| code.is_none_or(|code| (code as usize) < codes);
        for (idx, object) in self.model.vpi_objects.iter().enumerate() {
            if !code_in_bounds(object.code)
                || object.conns.iter().any(|conn| !code_in_bounds(conn.code))
            {
                return self.fail(
                    format_args!("vpi_objects[{idx}]"),
                    "VPI object references an out-of-bounds code entry",
                );
            }
        }

        for (idx, call) in self.model.vpi_compile_calls.iter().enumerate() {
            let path = format_args!("vpi_compile_calls[{idx}]");
            if call.args.iter().any(|arg| !code_in_bounds(arg.code)) {
                return self.fail(path, "VPI compile-call argument references no code entry");
            }
            if !call.name.starts_with('$') || call.name.len() < 2 {
                return self.fail(path, "VPI compile-call name must start with `$`");
            }
            if call.args.len() > LLG_MAX_VPI_ARGS {
                return self.fail(path, "VPI compile-call exceeds the argument limit");
            }
            if call.name.contains('\0') {
                return self.fail(path, "VPI compile-call name must not contain NUL bytes");
            }
            for (arg_idx, arg) in call.args.iter().enumerate() {
                if arg.real {
                    if arg.width != 0 {
                        return self.fail(
                            format_args!("{path}.args[{arg_idx}]"),
                            "real VPI compile-call arguments must have zero width",
                        );
                    }
                } else {
                    self.validate_width(arg.width, format_args!("{path}.args[{arg_idx}].width"))?;
                }
            }
        }

        for (idx, redrive) in self.model.redrives.iter().enumerate() {
            let path = format_args!("redrives[{idx}]");
            let signal_in_bounds = |signal: usize| signal < self.model.signals.len();
            let targets_in_bounds = redrive.targets.iter().all(|target| match target {
                crate::sim::ir::IrRedriveTarget::Signal(signal) => signal_in_bounds(*signal),
                crate::sim::ir::IrRedriveTarget::Array(array) => *array < self.model.arrays.len(),
                crate::sim::ir::IrRedriveTarget::Element(array, cell) => self
                    .model
                    .arrays
                    .get(*array)
                    .is_some_and(|array| *cell < array.total && !array.real && !array.sparse()),
            });
            if redrive.targets.is_empty() || !targets_in_bounds {
                return self.fail(path, "redrive names no variable");
            }
            match &redrive.action {
                crate::sim::ir::IrRedriveAction::Copy(source) => {
                    let packed = |signal: usize| {
                        self.model
                            .signals
                            .get(signal)
                            .and_then(|signal| match signal.ty {
                                crate::sim::ir::IrType::Packed { .. } => Some(signal.ty),
                                crate::sim::ir::IrType::Real { .. } => None,
                            })
                    };
                    let [crate::sim::ir::IrRedriveTarget::Signal(target)] =
                        redrive.targets.as_slice()
                    else {
                        return self.fail(path, "a copied redrive has one variable target");
                    };
                    if packed(*source).is_none() || packed(*source) != packed(*target) {
                        return self
                            .fail(path, "a copied redrive needs packed signals of one type");
                    }
                }
                crate::sim::ir::IrRedriveAction::Evaluate(body) => {
                    self.validate_stmts(body, &[], format_args!("{path}.body"))?;
                }
                crate::sim::ir::IrRedriveAction::Constant(constant) => {
                    if self.redrive_cell_width(&redrive.targets) != Some(constant.width)
                        || constant.real.is_some()
                        || constant.fill.is_some()
                    {
                        return self.fail(
                            path,
                            "a constant redrive needs one packed variable of the constant's width",
                        );
                    }
                }
                crate::sim::ir::IrRedriveAction::ConstantBits { lsb, value } => {
                    let fits = self
                        .redrive_cell_width(&redrive.targets)
                        .zip(lsb.checked_add(value.width))
                        .is_some_and(|(width, end)| value.width > 0 && end <= width);
                    if !fits || value.real.is_some() || value.fill.is_some() {
                        return self.fail(
                            path,
                            "a constant bits redrive needs one packed variable holding its bits",
                        );
                    }
                }
                crate::sim::ir::IrRedriveAction::Committed => {}
            }
        }

        for (idx, container) in self.model.containers.iter().enumerate() {
            validate_container_element(
                &container.element,
                format_args!("containers[{idx}].element"),
            )?;
            if !container.element.is_packed()
                && !matches!(
                    container.kind,
                    IrContainerKind::Dynamic
                        | IrContainerKind::Queue { .. }
                        | IrContainerKind::Associative { .. }
                )
            {
                return self.fail(
                    format_args!("containers[{idx}].element"),
                    "non-packed elements require a descriptor-backed container",
                );
            }
            if let IrContainerKind::Associative {
                key: IrAssocKey::Integral { width, .. },
            } = container.kind
            {
                self.validate_width(width, format_args!("containers[{idx}].key"))?;
            }
            if let Some((class, field)) = container.class_field {
                if self
                    .model
                    .classes
                    .get(class)
                    .and_then(|layout| layout.fields.get(field))
                    .is_none()
                {
                    return self.fail(
                        format_args!("containers[{idx}].class_field"),
                        "class property is out of bounds",
                    );
                }
            }
            if let Some(receiver) = &container.receiver {
                if container.class_field.is_none() || !receiver.is_plain_receiver() {
                    return self.fail(
                        format_args!("containers[{idx}].receiver"),
                        "a receiver qualifies only a class property container and must be a plain handle read",
                    );
                }
                let mut plain = receiver;
                while let IrChandleExpr::Required { handle, .. } = plain {
                    plain = handle;
                }
                if let IrChandleExpr::Read(object) = plain {
                    if self.model.objects.get(*object).map(|object| &object.ty)
                        != Some(&IrObjectType::Chandle)
                    {
                        return self.fail(
                            format_args!("containers[{idx}].receiver"),
                            "receiver object is not a handle",
                        );
                    }
                }
            }
            if let Some(size) = container.initial_size {
                if size == 0 {
                    return self.fail(
                        format_args!("containers[{idx}].initial_size"),
                        "initial container size must be non-zero",
                    );
                }
                if !matches!(container.kind, IrContainerKind::Dynamic) {
                    return self.fail(
                        format_args!("containers[{idx}].initial_size"),
                        "only dynamic containers may have an initial size",
                    );
                }
                if !container.element.is_packed() && size > LLG_MAX_FIXED_ARRAY_CELLS {
                    return self.fail(
                        format_args!("containers[{idx}].initial_size"),
                        format!(
                            "fixed-array cell count {size} exceeds selected cell-wise storage limit {LLG_MAX_FIXED_ARRAY_CELLS}"
                        ),
                    );
                }
            }
        }
        for object in &self.model.objects {
            if let Some(initial) = &object.initial {
                if object.ty != IrObjectType::String {
                    return self.fail("objects", "non-string initializer");
                }
                initial.validate(&self.model, None)?;
                let mut result = Ok(());
                initial.expressions(&mut |expr| {
                    result = result.clone().and_then(|_| {
                        self.validate_expr(expr, &[], format_args!("object.initial"))
                    });
                });
                result?;
            }
        }
        for (idx, signal) in self.model.signals.iter().enumerate() {
            let path = format_args!("signals[{idx}]");
            self.validate_type(&signal.ty, format_args!("{path}.ty"))?;
            if let Some(value) = &signal.fixed_default {
                self.validate_storage_default(value, signal.ty.width(), signal.ty.signed(), path)?;
            }
            if !signal.net_alias.is_empty() {
                if !matches!(signal.ty, IrType::Packed { .. }) {
                    return self.fail(
                        format_args!("{path}.net_alias"),
                        "true-net alias bindings require packed signal storage",
                    );
                }
                if signal.alias.is_some() {
                    return self.fail(
                        format_args!("{path}.net_alias"),
                        "true-net alias storage cannot also be a variable alias",
                    );
                }
                if signal.net_driver.is_some() {
                    return self.fail(
                        format_args!("{path}.net_alias"),
                        "true-net alias storage cannot also be an inout driver",
                    );
                }
                let mut signal_bits = HashSet::new();
                for (binding_idx, binding) in signal.net_alias.iter().enumerate() {
                    let binding_path = format_args!("{path}.net_alias[{binding_idx}]");
                    let group = self.model.net_groups.get(binding.group).ok_or_else(|| {
                        IrValidationError::new(
                            format_args!("{binding_path}.group"),
                            format!("net-group index {} is out of bounds", binding.group),
                        )
                    })?;
                    if group.stored_cell.is_some() {
                        return self.fail(
                            format_args!("{binding_path}.group"),
                            "a group stored in its net-array cell has no views",
                        );
                    }
                    if binding.slot >= group.n_drivers {
                        return self.fail(
                            format_args!("{binding_path}.slot"),
                            format!(
                                "driver slot {} is out of bounds for group {}",
                                binding.slot, binding.group
                            ),
                        );
                    }
                    if binding.group_bit >= group.width {
                        return self.fail(
                            format_args!("{binding_path}.group_bit"),
                            format!(
                                "group bit {} is out of bounds for group {}",
                                binding.group_bit, binding.group
                            ),
                        );
                    }
                    if binding.signal_bit >= signal.ty.width() {
                        return self.fail(
                            format_args!("{binding_path}.signal_bit"),
                            format!(
                                "signal bit {} is out of bounds for signal width {}",
                                binding.signal_bit,
                                signal.ty.width()
                            ),
                        );
                    }
                    if !signal_bits.insert(binding.signal_bit) {
                        return self.fail(
                            format_args!("{binding_path}.signal_bit"),
                            "signal bit has more than one canonical alias binding",
                        );
                    }
                }
            }
            if signal.alias.is_some() && signal.net_driver.is_some() {
                return self.fail(
                    format_args!("{path}.alias"),
                    "net driver cannot also be a variable alias",
                );
            }
            if let Some((group, slot)) = signal.net_driver {
                let net = self.model.net_groups.get(group).ok_or_else(|| {
                    IrValidationError::new(
                        format_args!("{path}.net_driver"),
                        format!("net-group index {group} is out of bounds"),
                    )
                })?;
                if slot >= net.n_drivers || net.stored_cell.is_some() {
                    return self.fail(
                        format_args!("{path}.net_driver"),
                        format!("driver slot {slot} is out of bounds for group {group}"),
                    );
                }
                if signal.ty.width() != net.width || signal.ty.signed() != net.signed {
                    return self.fail(
                        format_args!("{path}.net_driver"),
                        "signal type does not match its net group",
                    );
                }
            } else if let Some(target) = signal.alias {
                let canonical = self.model.signals.get(target).ok_or_else(|| {
                    IrValidationError::new(
                        format_args!("{path}.alias"),
                        "alias target is out of bounds",
                    )
                })?;
                // A collapsed port sink may share a resolved net's cell.
                if target == idx
                    || canonical.alias.is_some()
                    || !canonical.net_alias.is_empty()
                    || canonical.ty != signal.ty
                    || canonical.c_name != signal.c_name
                    || (!signal.omit && canonical.omit)
                {
                    return self.fail(
                        format_args!("{path}.alias"),
                        "alias must name matching canonical storage",
                    );
                }
            }
        }

        for (idx, group) in self.model.net_groups.iter().enumerate() {
            let path = format_args!("net_groups[{idx}]");
            self.validate_width(group.width, format_args!("{path}.width"))?;
            if let Some((array, element)) = group.stored_cell {
                let stored = self
                    .model
                    .arrays
                    .get(array)
                    .and_then(|array| array.net.as_ref())
                    .is_some_and(|net| {
                        net.stored
                            .binary_search_by_key(&element, |(cell, _)| *cell)
                            .is_ok()
                    });
                if !group.plain || !stored {
                    return self.fail(
                        format_args!("{path}.stored_cell"),
                        "a stored group is plain and names a stored net-array cell",
                    );
                }
            }
            if group.n_drivers == 0 {
                return self.fail(format_args!("{path}.n_drivers"), "net group has no drivers");
            }
            if group.n_drivers > LLG_MAX_NET_DRIVERS {
                return self.fail(
                    format_args!("{path}.n_drivers"),
                    "net group driver count exceeds the runtime integer range",
                );
            }
            if group.driver_strengths.len() != group.n_drivers {
                return self.fail(
                    format_args!("{path}.driver_strengths"),
                    "net group strength count does not match its driver count",
                );
            }
            if let Some((strength_idx, _)) = group
                .driver_strengths
                .iter()
                .enumerate()
                .find(|(_, (strength0, strength1))| *strength0 > 7 || *strength1 > 7)
            {
                return self.fail(
                    format_args!("{path}.driver_strengths[{strength_idx}]"),
                    "net driver strength is outside the IEEE 1800 strength scale",
                );
            }
            if group.runtime_delay && group.propagation_delay.is_none() {
                return self.fail(
                    format_args!("{path}.runtime_delay"),
                    "a runtime-valued net delay needs a propagation delay",
                );
            }
            if !group.propagation_segments.is_empty() && group.propagation_delay.is_none() {
                return self.fail(
                    format_args!("{path}.propagation_segments"),
                    "only a net with a net delay has propagation segments",
                );
            }
            let mut previous = 0u32;
            for (index, &start) in group.propagation_segments.iter().enumerate() {
                if start <= previous || start >= group.width {
                    return self.fail(
                        format_args!("{path}.propagation_segments[{index}]"),
                        "propagation segment starts must ascend strictly inside the net",
                    );
                }
                previous = start;
            }
            if let Some(view) = group.strength_view {
                let valid = self.model.signals.get(view).is_some_and(|signal| {
                    signal.net_driver.is_none()
                        && signal.ty.two_state()
                        && u64::from(signal.ty.width()) == u64::from(group.width) * 8
                });
                if !valid {
                    return self.fail(
                        format_args!("{path}.strength_view"),
                        "net strength view must be a two-state signal of eight bits per net bit",
                    );
                }
            }
        }

        let mut next_endpoint = 0u32;
        let mut next_procedural = 0u32;
        for (idx, assertion) in self.model.assertions.iter().enumerate() {
            let path = format_args!("assertions[{idx}]");
            if let Some(future) = &assertion.future {
                if future.clock >= self.model.sampled_clocks.len() {
                    return self.fail(
                        format_args!("{path}.future.clock"),
                        "future sampled value assertion must name a sampled global clock",
                    );
                }
                if assertion.kind == IrConcurrentAssertionKind::Expect
                    || assertion.endpoint.is_some()
                {
                    return self.fail(
                        format_args!("{path}.future"),
                        "an expect or sequence end point cannot defer its evaluation",
                    );
                }
            }
            self.future_slots
                .set(assertion.future.as_ref().map(|future| future.slots));
            if let Some(index) = assertion.procedural {
                // Procedural assertions number themselves in table order and
                // exclude the other attempt-start policies.
                if index != next_procedural {
                    return self.fail(
                        format_args!("{path}.procedural"),
                        "procedural assertions must be numbered in assertion-table order",
                    );
                }
                next_procedural += 1;
                if assertion.single_attempt
                    || assertion.endpoint.is_some()
                    || matches!(assertion.kind, IrConcurrentAssertionKind::Expect)
                {
                    return self.fail(
                        format_args!("{path}.procedural"),
                        "a procedural assertion is a queued assert, assume or cover",
                    );
                }
            }
            if let Some(endpoint) = &assertion.endpoint {
                // Endpoints number themselves in table order, and are covers
                // of every match with no actions (see IrAssertionEndpoint).
                if endpoint.index != next_endpoint {
                    return self.fail(
                        format_args!("{path}.endpoint"),
                        "sequence endpoints must be numbered in assertion-table order",
                    );
                }
                next_endpoint += 1;
                if !matches!(assertion.kind, IrConcurrentAssertionKind::CoverSequence)
                    || assertion.pass_action.is_some()
                    || assertion.fail_action.is_some()
                    || assertion.property.is_some()
                {
                    return self.fail(
                        format_args!("{path}.endpoint"),
                        "a sequence endpoint must be an action-free sequence cover",
                    );
                }
                if self
                    .model
                    .events
                    .get(endpoint.event)
                    .is_none_or(|event| event.array_dims.is_some())
                {
                    return self.fail(
                        format_args!("{path}.endpoint.event"),
                        "sequence endpoint event must be a scalar named event",
                    );
                }
                for (signal, _) in &endpoint.matched_clocks {
                    if !self
                        .model
                        .signals
                        .get(*signal)
                        .is_some_and(|signal| !signal.omit && signal.ty.width() != 0)
                    {
                        return self.fail(
                            format_args!("{path}.endpoint.matched_clocks"),
                            "`.matched` clock must be an active packed signal",
                        );
                    }
                }
            }
            let Some(clock) = self.model.signals.get(assertion.clock_signal) else {
                return self.fail(
                    format_args!("{path}.clock_signal"),
                    "assertion clock signal index is out of bounds",
                );
            };
            if clock.omit || clock.ty.width() == 0 {
                return self.fail(
                    format_args!("{path}.clock_signal"),
                    "assertion clock must be an active packed signal",
                );
            }
            if let Some(gate) = assertion.clock_gate {
                if !self.model.sampled_clocks.get(gate).is_some_and(|clock| {
                    clock.gate.is_some()
                        && clock.kind
                            == crate::sim::ir::IrSampledClockKind::Edge {
                                signal: assertion.clock_signal,
                                posedge: assertion.posedge,
                            }
                }) {
                    return self.fail(
                        format_args!("{path}.clock_gate"),
                        "assertion clock gate must name a gated sampled clock on the assertion clock",
                    );
                }
            }
            if let Some(disable) = assertion.disable_signal {
                let Some(signal) = self.model.signals.get(disable) else {
                    return self.fail(
                        format_args!("{path}.disable_signal"),
                        "assertion disable signal index is out of bounds",
                    );
                };
                if signal.omit || signal.ty.width() == 0 {
                    return self.fail(
                        format_args!("{path}.disable_signal"),
                        "assertion disable must be an active packed signal",
                    );
                }
            }
            if let Some(condition) = &assertion.abort_condition {
                self.validate_expr(condition, &[], format_args!("{path}.abort_condition"))?;
                if condition.is_real() {
                    return self.fail(
                        format_args!("{path}.abort_condition"),
                        "assertion abort condition must be packed",
                    );
                }
            } else if assertion.abort_reject || assertion.abort_sync {
                return self.fail(path, "assertion abort flags require an abort condition");
            }
            if let Some(antecedent) = &assertion.antecedent {
                self.validate_expr(antecedent, &[], format_args!("{path}.antecedent"))?;
                if antecedent.is_real() {
                    return self.fail(
                        format_args!("{path}.antecedent"),
                        "assertion antecedent must be packed",
                    );
                }
            }
            if let Some(consequent) = &assertion.consequent {
                self.validate_expr(consequent, &[], format_args!("{path}.consequent"))?;
                if consequent.is_real() {
                    return self.fail(
                        format_args!("{path}.consequent"),
                        "assertion consequent must be packed",
                    );
                }
            }
            let has_sequence =
                assertion.antecedent_sequence.is_some() || assertion.consequent_sequence.is_some();
            if has_sequence && assertion.consequent_sequence.is_none() {
                return self.fail(path, "sequence assertion must have a consequent automaton");
            }
            if has_sequence && (assertion.antecedent.is_some() || assertion.consequent.is_some()) {
                return self.fail(
                    path,
                    "sequence assertion cannot mix direct and automaton expressions",
                );
            }
            if !has_sequence && assertion.consequent.is_none() && assertion.property.is_none() {
                return self.fail(path, "direct assertion must have a consequent expression");
            }
            for (name, sequence) in [
                (
                    "antecedent_sequence",
                    assertion.antecedent_sequence.as_ref(),
                ),
                (
                    "consequent_sequence",
                    assertion.consequent_sequence.as_ref(),
                ),
            ] {
                let Some(sequence) = sequence else { continue };
                self.validate_assertion_sequence(assertion, path, name, sequence)?;
            }
            if let Some(property) = &assertion.property {
                if has_sequence || assertion.antecedent.is_some() || assertion.consequent.is_some()
                {
                    return self.fail(
                        path,
                        "property assertion cannot mix a property program with direct or sequence forms",
                    );
                }
                property.validate_shape().map_err(|error| {
                    IrValidationError::new(format_args!("{path}.{}", error.path()), error.detail())
                })?;
                if let Some(first) = property.clocks.first() {
                    if first.signal != assertion.clock_signal || first.posedge != assertion.posedge
                    {
                        return self.fail(
                            format_args!("{path}.property.clocks"),
                            "a multiclocked property lists its leading clock first",
                        );
                    }
                }
                for (index, clock) in property.clocks.iter().enumerate() {
                    let valid = self
                        .model
                        .signals
                        .get(clock.signal)
                        .is_some_and(|signal| !signal.omit && signal.ty.width() != 0);
                    if !valid {
                        return self.fail(
                            format_args!("{path}.property.clocks[{index}]"),
                            "property clock must be an active packed signal",
                        );
                    }
                }
                for (index, sequence) in property.sequences.iter().enumerate() {
                    let name = format!("property.sequences[{index}]");
                    self.validate_assertion_sequence(assertion, path, &name, sequence)?;
                    let on_clock = |clock: Option<usize>, posedge: bool| {
                        clock.is_none_or(|clock| {
                            if property.clocks.is_empty() {
                                clock == assertion.clock_signal && posedge == assertion.posedge
                            } else {
                                property
                                    .clocks
                                    .iter()
                                    .any(|known| known.signal == clock && known.posedge == posedge)
                            }
                        })
                    };
                    if !on_clock(sequence.leading_clock, sequence.leading_posedge)
                        || !on_clock(sequence.trailing_clock, sequence.trailing_posedge)
                        || sequence.transitions.iter().any(|transition| {
                            !on_clock(transition.clock_signal, transition.clock_posedge)
                        })
                    {
                        return self.fail(
                            format_args!("{path}.{name}"),
                            "property-program sequences run on the program's clocks only",
                        );
                    }
                }
                for (index, atom) in property.atoms.iter().enumerate() {
                    self.validate_expr(atom, &[], format_args!("{path}.property.atoms[{index}]"))?;
                    if atom.is_real() {
                        return self.fail(
                            format_args!("{path}.property.atoms[{index}]"),
                            "property atom must be packed",
                        );
                    }
                }
            }
        }
        self.future_slots.set(None);

        for (idx, clock) in self.model.sampled_clocks.iter().enumerate() {
            let path = format_args!("sampled_clocks[{idx}]");
            if let crate::sim::ir::IrSampledClockKind::Edge { signal, .. } = &clock.kind {
                let Some(signal) = self.model.signals.get(*signal) else {
                    return self.fail(
                        format_args!("{path}.signal"),
                        "sampled clock signal index is out of bounds",
                    );
                };
                if signal.omit || signal.ty.width() == 0 {
                    return self.fail(
                        format_args!("{path}.signal"),
                        "sampled clock must be an active packed signal",
                    );
                }
            }
            if let Some(gate) = &clock.gate {
                self.validate_expr(gate, &[], format_args!("{path}.gate"))?;
                if gate.is_real() {
                    return self.fail(
                        format_args!("{path}.gate"),
                        "sampled clock gate must be packed",
                    );
                }
            }
        }

        for (idx, domain) in self.model.sampled_domains.iter().enumerate() {
            let path = format_args!("sampled_domains[{idx}]");
            if domain.clock >= self.model.sampled_clocks.len() {
                return self.fail(
                    format_args!("{path}.clock"),
                    "sampled domain clock index is out of bounds",
                );
            }
            self.validate_expr(&domain.sample, &[], format_args!("{path}.sample"))?;
            if domain.sample.is_real() {
                return self.fail(
                    format_args!("{path}.sample"),
                    "sampled value must be packed",
                );
            }
        }

        for (idx, array) in self.model.arrays.iter().enumerate() {
            let mut elements = HashSet::new();
            if array
                .net_elements
                .windows(2)
                .any(|pair| pair[0].0 >= pair[1].0)
            {
                return self.fail(
                    "array.net_elements",
                    "resolved array element bindings are not ascending",
                );
            }
            for (element, signal) in &array.net_elements {
                let signal = self.model.signals.get(*signal).ok_or_else(|| {
                    IrValidationError::new(
                        "array.net_elements",
                        "net signal index is out of bounds",
                    )
                })?;
                if array.real
                    || *element >= array.total
                    || !elements.insert(*element)
                    || (signal.net_driver.is_none() && signal.net_alias.is_empty())
                    || signal.ty.width() != array.elem_width
                {
                    return self.fail(
                        "array.net_elements",
                        "invalid resolved array element binding",
                    );
                }
            }
            if let Some(net) = &array.net {
                if net.stored.windows(2).any(|pair| pair[0].0 >= pair[1].0) {
                    return self.fail(
                        "array.net.stored",
                        "stored net-array cells are not ascending",
                    );
                }
                for (element, signal) in &net.stored {
                    let valid = self.model.signals.get(*signal).is_some_and(|signal| {
                        signal.net_driver.is_none()
                            && signal.net_alias.is_empty()
                            && signal.alias.is_none()
                            && signal.ty.width() == array.elem_width
                            && signal.c_name == format!("{}[{element}]", array.c_name)
                    });
                    if array.real || *element >= array.total || !valid || !elements.insert(*element)
                    {
                        return self.fail("array.net.stored", "invalid stored net-array cell");
                    }
                }
                let mut next = 0u64;
                let mut covered = elements.len() as u64;
                for run in &net.constant_cells {
                    let end = run.first.checked_add(run.count);
                    if array.real
                        || array.two_state
                        || run.count == 0
                        || run.first < next
                        || end.is_none_or(|end| end > array.total)
                    {
                        return self.fail("array.net", "invalid undriven net-cell run");
                    }
                    next = run.first + run.count;
                    covered += run.count;
                }
                let in_run = |element: u64| {
                    let position = net
                        .constant_cells
                        .partition_point(|run| run.first + run.count <= element);
                    net.constant_cells
                        .get(position)
                        .is_some_and(|run| run.first <= element)
                };
                if covered != array.total || elements.iter().any(|element| in_run(*element)) {
                    return self.fail(
                        "array.net",
                        "net-array cells must be published or undriven exactly once",
                    );
                }
            }

            let path = format_args!("arrays[{idx}]");
            for value in array
                .element_default
                .iter()
                .chain(array.element_uninitialized.iter())
            {
                if value.width != array.elem_width
                    || value.signed != array.signed
                    || value.real.is_some()
                {
                    return self.fail(path, "array element default has the wrong type");
                }
                self.validate_expr(
                    &IrExpr::new(
                        IrExprKind::Const(value.clone()),
                        array.elem_width,
                        array.signed,
                        None,
                    ),
                    &[],
                    path,
                )?;
            }

            if array.real {
                if array.elem_width != 0 {
                    return self.fail(
                        format_args!("{path}.elem_width"),
                        "real array elements must use zero width",
                    );
                }
            } else {
                self.validate_width(array.elem_width, format_args!("{path}.elem_width"))?;
            }
            if array.dims.is_empty() {
                return self.fail(format_args!("{path}.dims"), "array has no dimensions");
            }
            let mut total = 1u64;
            for (dim_idx, (left, right)) in array.dims.iter().copied().enumerate() {
                let extent = (i64::from(left) - i64::from(right))
                    .unsigned_abs()
                    .checked_add(1)
                    .ok_or_else(|| {
                        IrValidationError::new(
                            format_args!("{path}.dims[{dim_idx}]"),
                            "dimension extent overflows u64",
                        )
                    })?;
                total = total.checked_mul(extent).ok_or_else(|| {
                    IrValidationError::new(
                        format_args!("{path}.dims[{dim_idx}]"),
                        "dimension product overflows u64",
                    )
                })?;
            }
            if total > LLG_MAX_FIXED_ARRAY_CELLS {
                return self.fail(
                    format_args!("{path}.total"),
                    format!(
                        "fixed-array cell count {total} exceeds selected cell-wise storage limit {LLG_MAX_FIXED_ARRAY_CELLS}"
                    ),
                );
            }
            if total != array.total {
                return self.fail(
                    format_args!("{path}.total"),
                    format!(
                        "stored total {} does not match dimension product {total}",
                        array.total
                    ),
                );
            }
            if !array.sparse() && total > LLG_MAX_EAGER_ARRAY_CELLS {
                return self.fail(
                    format_args!("{path}.total"),
                    format!(
                        "fixed-array cell count {total} exceeds the limit {LLG_MAX_EAGER_ARRAY_CELLS} of storage allocated whole"
                    ),
                );
            }
        }

        self.validate_native_tables()?;
        super::patterns::validate_pattern_tables(&self.model)?;
        for (index, access) in self.model.native_accesses.iter().enumerate() {
            let path = format_args!("native_accesses[{index}]");
            if access.name != format!("_llg_access_{index}") {
                return self.fail(
                    path,
                    "native access identity does not match its table index",
                );
            }
            if !access.item_path.is_empty()
                && !matches!(
                    access.kind,
                    IrNativeAccessKind::ValueItem { .. } | IrNativeAccessKind::ElementItem { .. }
                )
            {
                return self.fail(path, "only native value items carry an item path");
            }
            if matches!(
                access.receiver,
                IrChandleExpr::ContainerElement { .. } | IrChandleExpr::ItemElement { .. }
            ) != matches!(access.kind, IrNativeAccessKind::ElementItem { .. })
            {
                return self.fail(
                    path,
                    "container element locators address element items only",
                );
            }
            let function = access
                .function
                .map(|index| {
                    self.model.funcs.get(index).ok_or_else(|| {
                        IrValidationError::new(path, "function reference is out of bounds")
                    })
                })
                .transpose()?;
            self.set_table_receiver(function);
            match access.kind {
                IrNativeAccessKind::ClassField { class, field } => {
                    if !self
                        .model
                        .classes
                        .get(class)
                        .is_some_and(|class| field < class.fields.len())
                    {
                        return self.fail(path, "class member reference is out of bounds");
                    }
                }
                IrNativeAccessKind::InterfaceMember { interface, member } => {
                    if !self
                        .model
                        .virtual_interfaces
                        .get(interface)
                        .is_some_and(|interface| member < interface.members.len())
                    {
                        return self.fail(path, "interface member reference is out of bounds");
                    }
                }
                IrNativeAccessKind::InterfaceEvent { interface, event } => {
                    let Some(interface) = self.model.virtual_interfaces.get(interface) else {
                        return self.fail(path, "interface event reference is out of bounds");
                    };
                    if event >= interface.events.len()
                        || interface.instances.iter().any(|instance| {
                            instance.events.len() != interface.events.len()
                                || instance
                                    .events
                                    .iter()
                                    .flatten()
                                    .any(|index| *index >= self.model.events.len())
                        })
                    {
                        return self.fail(path, "interface event reference is out of bounds");
                    }
                }
                IrNativeAccessKind::ElementItem { ty } => {
                    self.validate_element_leaf(&access.receiver, &access.item_path, ty, path)?;
                }
                IrNativeAccessKind::ClassContainer { class, field } => {
                    if !self
                        .model
                        .classes
                        .get(class)
                        .and_then(|class| class.fields.get(field))
                        .is_some_and(|field| field.container.is_some())
                    {
                        return self.fail(
                            path,
                            "class container reference is not a container property",
                        );
                    }
                }
                IrNativeAccessKind::ClassRecord { class, field } => {
                    if !self
                        .model
                        .classes
                        .get(class)
                        .and_then(|class| class.fields.get(field))
                        .is_some_and(|field| field.native_value.is_some())
                    {
                        return self.fail(
                            path,
                            "class record reference is not a native record property",
                        );
                    }
                }
                IrNativeAccessKind::MailboxCount => {}
                IrNativeAccessKind::InterfaceStorage {
                    interface,
                    slot,
                    part,
                } => self.validate_interface_part(interface, slot, part, path)?,
                IrNativeAccessKind::ValueItem { value, ty } => {
                    self.validate_native_leaf(value, &access.item_path, ty, path)?;
                    if access.receiver != IrChandleExpr::Null {
                        return self.fail(path, "native value item has no receiver");
                    }
                }
            }
            let formals = function.map_or(&[][..], |function| function.formals.as_slice());
            self.chandle_return
                .set(function.map(|function| function.ret_chandle));
            self.string_return
                .set(function.map(|function| function.ret_string));
            access
                .receiver
                .validate(&self.model, formals, self.chandle_return.get())?;
            let mut result = Ok(());
            access.receiver.expressions(&mut |expr| {
                result = result
                    .clone()
                    .and_then(|_| self.validate_expr(expr, formals, path));
            });
            result?;
            self.validate_container_scope(path)?;
        }
        for (index, allocation) in self.model.class_allocations.iter().enumerate() {
            let path = format_args!("class_allocations[{index}]");
            if allocation.class >= self.model.classes.len() || allocation.local.is_empty() {
                return self.fail(path, "invalid class allocation identity");
            }
            let function = allocation
                .function
                .map(|index| {
                    self.model.funcs.get(index).ok_or_else(|| {
                        IrValidationError::new(path, "function reference is out of bounds")
                    })
                })
                .transpose()?;
            let formals = function.map_or(&[][..], |function| function.formals.as_slice());
            self.chandle_return
                .set(function.map(|function| function.ret_chandle));
            self.string_return
                .set(function.map(|function| function.ret_string));
            self.set_table_receiver(function);
            self.validate_stmts(&allocation.body, formals, format_args!("{path}.body"))?;
        }

        for (idx, func) in self.model.model.funcs.iter().enumerate() {
            self.function.set(Some(func));
            self.model.receiver.set(Some(func.receiver_class));
            self.chandle_return.set(Some(func.ret_chandle));
            self.string_return.set(Some(func.ret_string));
            let path = format_args!("funcs[{idx}]");
            if (func.ret_chandle || func.ret_string) && func.ret.is_some()
                || func.ret_chandle && func.ret_string
            {
                return self.fail(path, "function has incompatible return types");
            }
            if let Some(value) = &func.return_default {
                let ty = func.ret.as_ref().ok_or_else(|| {
                    IrValidationError::new(path, "void function has a default value")
                })?;
                self.validate_storage_default(value, ty.width(), ty.signed(), path)?;
            }
            if let Some(signal_index) = func.return_signal {
                let signal = self.model.signals.get(signal_index).ok_or_else(|| {
                    IrValidationError::new(
                        format_args!("{path}.return_signal"),
                        "return signal is out of bounds",
                    )
                })?;
                let Some(return_type) = func.ret else {
                    return self.fail(
                        format_args!("{path}.return_signal"),
                        "function without a numeric return cannot own a return signal",
                    );
                };
                if func.automatic || func.ret_chandle || func.ret_string {
                    return self.fail(
                        format_args!("{path}.return_signal"),
                        "return signal requires a static numeric function",
                    );
                }
                if signal.ty != return_type || signal.net_driver.is_some() || signal.alias.is_some()
                {
                    return self.fail(
                        format_args!("{path}.return_signal"),
                        "return signal must be unaliased storage with the function return type",
                    );
                }
            }
            if let Some(ret) = &func.ret {
                self.validate_type(ret, format_args!("{path}.ret"))?;
            }
            for (formal_idx, formal) in func.formals.iter().enumerate() {
                if let Some(array) = formal.fixed_array {
                    if self
                        .model
                        .arrays
                        .get(array)
                        .is_none_or(|array| !array.sparse())
                        || formal.width != 0
                        || formal.real
                        || formal.string
                        || formal.chandle
                        || formal.fixed_shape.is_some()
                        || formal.fixed_default.is_some()
                    {
                        return self.fail(path, "invalid descriptor formal storage");
                    }
                }
                if let Some(array) = formal.real_array {
                    if self.model.arrays.get(array).is_none_or(|array| !array.real)
                        || formal.width != 0
                        || formal.real
                        || formal.string
                        || formal.chandle
                        || formal.fixed_array.is_some()
                        || formal.native_value.is_some()
                        || formal.fixed_shape.is_some()
                        || formal.fixed_default.is_some()
                    {
                        return self.fail(path, "invalid real-array formal storage");
                    }
                }
                if let Some(container) = formal.container {
                    // A `ref` container formal aliases caller storage, so it
                    // is an activation binding (SIM-008).
                    if self
                        .model
                        .container(container)
                        .is_none_or(|storage| formal.is_ref() && !storage.activation)
                        || formal.width != 0
                        || formal.real
                        || formal.string
                        || formal.chandle
                        || formal.event
                        || formal.fixed_array.is_some()
                        || formal.native_value.is_some()
                        || formal.real_array.is_some()
                        || formal.fixed_shape.is_some()
                        || formal.fixed_default.is_some()
                    {
                        return self.fail(path, "invalid container formal storage");
                    }
                }
                if let Some(value) = &formal.fixed_default {
                    self.validate_storage_default(value, formal.width, formal.signed, path)?;
                }
                if let Some(shape) = &formal.fixed_shape {
                    validate_container_element(
                        shape,
                        format_args!("{path}.formals[{formal_idx}].fixed_shape"),
                    )?;
                    if shape.fixed_packed_width() != Some(formal.width) {
                        return self
                            .fail(path, "fixed formal shape disagrees with its payload width");
                    }
                }
                if formal.const_ref && !formal.is_ref() {
                    return self.fail(
                        format_args!("{path}.formals[{formal_idx}].const_ref"),
                        "const qualification requires ref mode",
                    );
                }
                if formal.ref_static && !formal.is_ref() {
                    return self.fail(
                        format_args!("{path}.formals[{formal_idx}].ref_static"),
                        "ref static qualification requires ref mode",
                    );
                }
                if formal.fixed_array.is_none()
                    && formal.native_value.is_none()
                    && formal.container.is_none()
                    && formal.real_array.is_none()
                    && !formal.chandle
                    && !formal.event
                    && !formal.real
                    && !formal.string
                {
                    self.validate_width(
                        formal.width,
                        format_args!("{path}.formals[{formal_idx}].width"),
                    )?;
                } else if formal.real && formal.width != 0 {
                    return self.fail(
                        format_args!("{path}.formals[{formal_idx}].width"),
                        "real formal must use zero width",
                    );
                }
            }
            for (local_idx, local) in func.locals.iter().enumerate() {
                let local_path = format_args!("{path}.locals[{local_idx}]");
                if let Some(value) = &local.fixed_default {
                    self.validate_storage_default(value, local.width, local.signed, local_path)?;
                }
                if !local.real && !local.string {
                    self.validate_width(local.width, format_args!("{local_path}.width"))?;
                } else if local.width != 0 {
                    return self.fail(
                        format_args!("{local_path}.width"),
                        "real local must use zero width",
                    );
                }
                if let Some(initial) = &local.initial {
                    self.validate_expr(
                        initial,
                        &func.formals,
                        format_args!("{local_path}.initial"),
                    )?;
                    if initial.is_real() != local.real
                        || initial.width != local.width
                        || initial.signed != local.signed
                    {
                        return self.fail(
                            format_args!("{local_path}.initial"),
                            "local initializer type disagrees with its declaration",
                        );
                    }
                }
            }
            // A feed lowered in its caller's scope names the caller's formals
            // and the records it borrows, as the caller's code would.
            let body_formals = match &func.caller_frame {
                Some(frame) => frame
                    .formals()
                    .and_then(|caller| self.model.funcs.get(caller))
                    .map_or(&[][..], |caller| caller.formals.as_slice()),
                None => func.formals.as_slice(),
            };
            let captures = func
                .caller_frame
                .as_ref()
                .map_or(&[][..], |frame| frame.captures());
            // The caller's arrays it borrows are in scope like its records.
            let arrays = captures
                .iter()
                .filter(|capture| capture.storage().kind() == StorageKind::Array)
                .filter_map(|capture| match capture.initial().kind() {
                    IrExprKind::LocalRead(name) => crate::sim::ir::fixed_array_capture_index(name)
                        .filter(|index| *index < self.model.arrays.len()),
                    _ => None,
                })
                .collect::<HashSet<_>>();
            self.fixed_activations.borrow_mut().push(arrays);
            let result =
                self.with_captured_native_values(captures, Some(func.receiver_class), path, || {
                    self.validate_pre_fns(&func.pre_fns, body_formals, path)?;
                    self.validate_stmts(&func.body, body_formals, format_args!("{path}.body"))
                });
            self.fixed_activations.borrow_mut().pop();
            result?;
        }

        self.chandle_return.set(None);
        self.string_return.set(None);
        self.function.set(None);
        for (idx, process) in self.model.processes.iter().enumerate() {
            let path = format_args!("processes[{idx}]");
            // The write set includes what the called methods write.
            self.model.receiver.set(None);
            for (write_idx, write) in process.writes.iter().enumerate() {
                if !self.valid_dependency(write) {
                    return self.fail(
                        format_args!("{path}.writes[{write_idx}]"),
                        "process write must name active storage",
                    );
                }
            }
            self.model.receiver.set(Some(None));
            self.validate_pre_fns(&process.pre_fns, &[], path)?;
            self.validate_stmts(&process.body, &[], format_args!("{path}.body"))?;
        }

        for (idx, step) in self.model.init_steps.iter().enumerate() {
            self.validate_init_step(step, format_args!("init_steps[{idx}]"))?;
        }

        self.validate_spawns(&self.model.spawns, format_args!("spawns"))?;
        self.validate_spawns(&self.model.final_spawns, format_args!("final_spawns"))?;
        let normal: HashSet<&str> = self.model.spawns.iter().map(String::as_str).collect();
        if let Some(name) = self
            .model
            .final_spawns
            .iter()
            .find(|name| normal.contains(name.as_str()))
        {
            return self.fail(
                "final_spawns",
                format!("process `{name}` is registered as both normal and final"),
            );
        }
        Ok(())
    }
    /// Checks shared by every automaton an assertion owns: the antecedent and
    /// consequent graphs and the sequences of a property program.
    fn validate_assertion_sequence(
        &self,
        assertion: &crate::sim::ir::IrAssertion,
        path: IrPath<'_>,
        name: &str,
        sequence: &crate::sim::ir::IrSequence,
    ) -> Result<(), IrValidationError> {
        if sequence.states == 0
            || sequence.start >= sequence.states
            || sequence.accept >= sequence.states
        {
            return self.fail(
                format_args!("{path}.{name}"),
                "sequence automaton has invalid state or transition storage",
            );
        }
        for (label, clock) in [
            ("leading_clock", sequence.leading_clock),
            ("trailing_clock", sequence.trailing_clock),
        ] {
            if let Some(clock) = clock {
                if self
                    .model
                    .signals
                    .get(clock)
                    .is_none_or(|signal| signal.omit || signal.ty.width() == 0)
                {
                    return self.fail(
                        format_args!("{path}.{name}.{label}"),
                        "sequence clock must be active packed storage",
                    );
                }
            }
        }
        if sequence.initializer_slots.len() != sequence.initializers.len()
            || sequence
                .initializer_slots
                .iter()
                .any(|slot| *slot as usize >= sequence.locals.len())
        {
            return Err(IrValidationError::new(
                format_args!("{path}.{name}.initializer_slots"),
                "invalid initializer slot",
            ));
        }
        if !sequence.first_match_states.is_empty() {
            return self.fail(
                format_args!("{path}.{name}.first_match_states"),
                "first_match requires scoped transitions",
            );
        }
        let mut declarations = std::collections::HashSet::new();
        for local in &sequence.locals {
            if local.declaration == 0 || !declarations.insert(local.declaration) {
                return self.fail(
                    format_args!("{path}.{name}.locals"),
                    "invalid or duplicate local declaration identity",
                );
            }
        }
        let mut entries = std::collections::HashSet::new();
        let mut exits = std::collections::HashSet::new();
        for transition in &sequence.transitions {
            if transition.enter_scope.is_some() && transition.exit_scope.is_some() {
                return self.fail(
                    format_args!("{path}.{name}.scope"),
                    "one edge cannot both enter and exit a scope",
                );
            }
            for (scope, set) in [
                (transition.enter_scope, &mut entries),
                (transition.exit_scope, &mut exits),
            ] {
                if let Some(scope) = scope {
                    if scope == 0 {
                        return self.fail(
                            format_args!("{path}.{name}.scope"),
                            "zero scope identity is reserved",
                        );
                    }
                    set.insert(scope);
                }
            }
        }
        if entries != exits {
            return self.fail(
                format_args!("{path}.{name}.scope"),
                "unpaired first_match scope",
            );
        }
        crate::sim::ir::assertions::validate_sequence_joins(
            sequence.states,
            &sequence.transitions,
            &sequence.joins,
        )?;
        for (transition_index, transition) in sequence.transitions.iter().enumerate() {
            if transition.from >= sequence.states || transition.to >= sequence.states {
                return self.fail(
                    format_args!("{path}.{name}.transitions[{transition_index}]"),
                    "sequence transition state is out of bounds",
                );
            }
            if transition
                .delay
                .max
                .is_some_and(|max| max < transition.delay.min)
            {
                return self.fail(
                    format_args!("{path}.{name}.transitions[{transition_index}].delay"),
                    "sequence transition delay range is inverted",
                );
            }
            if let Some(clock_signal) = transition.clock_signal {
                let Some(clock) = self.model.signals.get(clock_signal) else {
                    return self.fail(
                        format_args!("{path}.{name}.transitions[{transition_index}].clock_signal"),
                        "sequence transition clock signal is out of bounds",
                    );
                };
                if clock.omit || clock.ty.width() == 0 {
                    return self.fail(
                        format_args!("{path}.{name}.transitions[{transition_index}].clock_signal"),
                        "sequence transition clock must be active packed storage",
                    );
                }
            }
            if transition
                .atom
                .is_some_and(|atom| atom as usize >= sequence.atoms.len())
            {
                return self.fail(
                    format_args!("{path}.{name}.transitions[{transition_index}].atom"),
                    "sequence transition atom is out of bounds",
                );
            }
            match (transition.match_start, transition.match_count) {
                (None, 0) => {}
                (Some(start), count) => {
                    let Some(end) = start.checked_add(count) else {
                        return self.fail(
                            format_args!(
                                "{path}.{name}.transitions[{transition_index}].match_count"
                            ),
                            "sequence match-item range overflows",
                        );
                    };
                    if end as usize > sequence.match_items.len() {
                        return self.fail(
                            format_args!(
                                "{path}.{name}.transitions[{transition_index}].match_start"
                            ),
                            "sequence match-item range is out of bounds",
                        );
                    }
                }
                (None, _) => {
                    return self.fail(
                        format_args!("{path}.{name}.transitions[{transition_index}].match_count"),
                        "non-empty sequence match-item range has no start",
                    );
                }
            }
        }
        for (atom_index, atom) in sequence.atoms.iter().enumerate() {
            self.validate_expr(atom, &[], format_args!("{path}.{name}.atoms[{atom_index}]"))?;
            if atom.is_real() {
                return self.fail(
                    format_args!("{path}.{name}.atoms[{atom_index}]"),
                    "sequence atom must be packed",
                );
            }
        }
        for (local_index, local) in sequence.locals.iter().enumerate() {
            if local.width == 0 {
                return self.fail(
                    format_args!("{path}.{name}.locals[{local_index}].width"),
                    "local assertion variable must have a packed width",
                );
            }
        }
        let root_domain = (assertion.clock_signal, assertion.posedge);
        let leading_domain = sequence
            .leading_clock
            .map(|clock| (clock, sequence.leading_posedge))
            .unwrap_or(root_domain);
        let mut outgoing = std::collections::HashMap::new();
        for (index, transition) in sequence.transitions.iter().enumerate() {
            outgoing
                .entry(transition.from)
                .or_insert_with(Vec::new)
                .push((index, transition));
        }
        let mut pending = vec![(sequence.start, leading_domain)];
        let mut reached = std::collections::HashSet::new();
        while let Some((state, from_domain)) = pending.pop() {
            if !reached.insert((state, from_domain)) {
                continue;
            }
            for (index, transition) in outgoing.get(&state).into_iter().flatten() {
                let to_domain = transition
                    .clock_signal
                    .map(|clock| (clock, transition.clock_posedge))
                    .unwrap_or(root_domain);
                if from_domain != to_domain
                    && !matches!(
                        (transition.delay.min, transition.delay.max),
                        (0, Some(0)) | (1, Some(1))
                    )
                {
                    return self.fail(
                        format_args!("{path}.{name}.transitions[{index}].delay"),
                        "cross-clock sequence boundaries require an exact ##0 or ##1 delay",
                    );
                }
                pending.push((transition.to, to_domain));
            }
        }
        for (item_index, item) in sequence.match_items.iter().enumerate() {
            self.validate_expr(
                item,
                &[],
                format_args!("{path}.{name}.match_items[{item_index}]"),
            )?;
            if item.is_real() {
                return self.fail(
                    format_args!("{path}.{name}.match_items[{item_index}]"),
                    "sequence match item must be a packed expression",
                );
            }
        }
        for (initializer_index, initializer) in sequence.initializers.iter().enumerate() {
            self.validate_expr(
                initializer,
                &[],
                format_args!("{path}.{name}.initializers[{initializer_index}]"),
            )?;
            if initializer.is_real() {
                return self.fail(
                    format_args!("{path}.{name}.initializers[{initializer_index}]"),
                    "sequence local initializer must be packed",
                );
            }
        }
        Ok(())
    }
}

impl Validator<'_> {
    /// Switch networks: distinct nodes inside their net groups, ascending
    /// network starts that partition the nodes, and switches whose two
    /// distinct terminals lie in one network.
    fn validate_switch_network(&self) -> ValidationResult {
        let network = &self.model.switch_network;
        let path = "switch_network";
        if network.nodes.is_empty() {
            if !network.switches.is_empty() || !network.components.is_empty() {
                return self.fail(path, "switches without nodes");
            }
            return Ok(());
        }
        if u32::try_from(network.nodes.len()).is_err()
            || u32::try_from(network.switches.len()).is_err()
        {
            return self.fail(path, "switch network exceeds the runtime index range");
        }
        if network.components.first() != Some(&0)
            || network.components.windows(2).any(|pair| pair[0] >= pair[1])
            || network
                .components
                .last()
                .is_some_and(|last| *last as usize >= network.nodes.len())
        {
            return self.fail(path, "switch networks must partition the nodes in order");
        }
        let mut seen = HashSet::new();
        for (index, node) in network.nodes.iter().enumerate() {
            let Some(group) = self.model.net_groups.get(node.group) else {
                return self.fail(
                    format_args!("{path}.nodes[{index}]"),
                    "node names no net group",
                );
            };
            if node.bit >= group.width {
                return self.fail(
                    format_args!("{path}.nodes[{index}]"),
                    "node bit outside its net",
                );
            }
            if !seen.insert(*node) {
                return self.fail(format_args!("{path}.nodes[{index}]"), "node listed twice");
            }
        }
        for (index, switch) in network.switches.iter().enumerate() {
            let (Some(a), Some(b)) = (
                network.component_of(switch.a),
                network.component_of(switch.b),
            ) else {
                return self.fail(
                    format_args!("{path}.switches[{index}]"),
                    "switch names no node",
                );
            };
            if switch.a == switch.b || a != b {
                return self.fail(
                    format_args!("{path}.switches[{index}]"),
                    "switch must join two nodes of one network",
                );
            }
        }
        let mut controlled = HashSet::new();
        for (index, control) in network.controls.iter().enumerate() {
            let at = format_args!("{path}.controls[{index}]");
            if !network
                .switches
                .get(control.switch as usize)
                .is_some_and(|switch| switch.controlled)
            {
                return self.fail(at, "control names no controlled switch");
            }
            if !controlled.insert(control.switch) {
                return self.fail(at, "switch has two controls");
            }
            let Some(signal) = self.model.signals.get(control.signal) else {
                return self.fail(at, "control names no signal");
            };
            match &signal.ty {
                IrType::Packed { width, .. } if control.bit < *width => {}
                _ => return self.fail(at, "control bit outside a packed signal"),
            }
        }
        Ok(())
    }

    /// Startup registers each clocking history source by address, so each
    /// must name active packed storage.
    fn validate_clocking_history(&self) -> ValidationResult {
        for name in &self.model.clocking_history {
            if !self.valid_dependency(&IrDependency::scalar(name)) {
                return self.fail(
                    format_args!("clocking_history[{name}]"),
                    "a clocking history source must name active packed storage",
                );
            }
        }
        Ok(())
    }

    /// Active free checker variables are ascending packed signals; each set
    /// names a declared capture-free solve callback and assume statements.
    fn validate_free_variables(&self) -> ValidationResult {
        let variables = &self.model.free_variables;
        if variables.windows(2).any(|pair| pair[0] >= pair[1]) {
            return self.fail(
                "free_variables",
                "free variables must be strictly ascending",
            );
        }
        for (idx, signal) in variables.iter().enumerate() {
            if !matches!(
                self.model.signals.get(*signal),
                Some(IrSignal {
                    ty: IrType::Packed { .. },
                    ..
                })
            ) {
                return self.fail(
                    format_args!("free_variables[{idx}]"),
                    "a free variable must be packed signal storage",
                );
            }
        }
        for (idx, set) in self.model.free_sets.iter().enumerate() {
            let path = format_args!("free_sets[{idx}]");
            if set.label.is_empty() || set.label.contains('\0') {
                return self.fail(path, "free variable set label must be non-empty C text");
            }
            let declared = self.model.processes.iter().any(|process| {
                process.callback_host
                    && process.pre_fns.iter().any(|pre| {
                        matches!(
                            pre,
                            IrPreFn::DeferredAssertion { c_name, captures, .. }
                                if *c_name == set.solve && captures.is_empty()
                        )
                    })
            });
            if !declared {
                return self.fail(path, "free variable solve callback is not declared");
            }
            for identity in &set.assumes {
                if !self.model.assertions.iter().any(|assertion| {
                    assertion.identity == *identity
                        && assertion.kind == IrConcurrentAssertionKind::Assume
                }) {
                    return self.fail(
                        path,
                        format!("free variable set names unknown assume {identity}"),
                    );
                }
            }
        }
        Ok(())
    }
}
