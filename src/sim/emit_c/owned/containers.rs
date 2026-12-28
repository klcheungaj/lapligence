//! Container storage operations with ordered, registered operand owners.
use super::native::{NativeKind, NativeValue};
use super::*;
mod expressions;
mod keys;
mod statements;
pub(in crate::sim::emit_c) use keys::key_adapters;
pub(super) use statements::locate_request;

fn name(frame: &Frame<'_, '_>, index: usize) -> Result<String, String> {
    frame.container_name(index)
}

impl Frame<'_, '_> {
    /// C lvalue of container `index`: its global for model storage, or the
    /// binding of an activation container declared or bound in this frame.
    pub(super) fn container_name(&self, index: usize) -> Result<String, String> {
        let container = self
            .ctx
            .model
            .containers
            .get(index)
            .ok_or("container reference is out of bounds")?;
        if let Some((class, field)) = container.class_field {
            if let Some(receiver) = &container.receiver {
                // The property selected through an explicit handle (SIM-011),
                // re-read at each use.
                let required = matches!(receiver, IrChandleExpr::Required { .. });
                let receiver = self.plain_handle_code(receiver, 0)?;
                if required && !self.quiet_receivers {
                    let mut checks = self.container_receivers.borrow_mut();
                    if !checks.contains(&receiver) {
                        checks.push(receiver.clone());
                    }
                }
                let (ty, _, _) = super::super::containers::activation_storage(container, "")?;
                return Ok(format!(
                    "(*({ty}*)llg_class_container({receiver}, {class}, {field}))"
                ));
            }
            // Per-object storage of an instance property.
            let receiver = self
                .implicit_receiver()
                .map_err(|_| "class container property used outside its class methods")?;
            let (ty, _, _) = super::super::containers::activation_storage(container, "")?;
            return Ok(format!(
                "(*({ty}*)llg_class_field({receiver}, {class}, {field}, 3)->value.handle)"
            ));
        }
        if !container.activation {
            return Ok(container.c_name.clone());
        }
        self.use_interface_view(crate::sim::ir::IrInterfaceStorage::Container(index));
        self.containers
            .get(&index)
            .cloned()
            .ok_or_else(|| "container used before its lexical declaration".to_owned())
    }

    /// The receiver of an unqualified instance property: `this` of the
    /// enclosing method, or the copy a detached function branch captured
    /// under the same name.
    pub(super) fn implicit_receiver(&self) -> Result<String, String> {
        self.plain_handle_code(&IrChandleExpr::LocalRead("_this".to_owned()), 0)
    }

    /// C expression of a plain handle read (`IrChandleExpr::is_plain_receiver`)
    /// that emits no statements, so container names can embed it.
    pub(super) fn plain_handle_code(
        &self,
        value: &IrChandleExpr,
        depth: usize,
    ) -> Result<String, String> {
        if depth > 256 {
            return Err("cyclic or excessively deep class property receiver".to_owned());
        }
        let local = |name: &str| {
            self.native_bindings
                .get(name)
                .filter(|binding| binding.kind == NativeKind::Chandle)
                .map(|binding| format!("*({})", binding.address))
                .ok_or_else(|| format!("class property receiver `{name}` has no handle storage"))
        };
        match value {
            IrChandleExpr::Read(index) => Ok(self.ctx.model.objects[*index].c_name.clone()),
            IrChandleExpr::Required { handle, site } => Ok(format!(
                "llg_class_require({}, {})",
                self.plain_handle_code(handle, depth + 1)?,
                c_string_literal(site)
            )),
            IrChandleExpr::LocalRead(name)
                if name == "_this" && self.ctx.func.is_some_and(|f| f.receiver_class.is_some()) =>
            {
                Ok("_this".to_owned())
            }
            IrChandleExpr::LocalRead(name) => {
                let Some(access) = self.ctx.model.native_access(name).map(|(_, access)| access)
                else {
                    return local(name);
                };
                match access.kind {
                    IrNativeAccessKind::ClassField { class, field }
                        if self.ctx.model.classes[class].fields[field].ty
                            == IrClassFieldType::Chandle =>
                    {
                        Ok(format!(
                            "llg_class_field({}, {class}, {field}, 3)->value.handle",
                            self.plain_handle_code(&access.receiver, depth + 1)?
                        ))
                    }
                    _ => Err(format!(
                        "class property receiver `{name}` is not a handle property"
                    )),
                }
            }
            IrChandleExpr::FormalRead(index) => {
                let formal = self
                    .formal_function()
                    .and_then(|function| function.formals.get(*index))
                    .ok_or_else(|| "handle formal outside a function".to_owned())?;
                if formal.is_ref() {
                    Ok(format!("*r{index}"))
                } else if formal.is_out {
                    Ok(format!("*o{index}"))
                } else {
                    local(&format!("a{index}"))
                }
            }
            _ => Err("class property receiver is not a plain handle read".to_owned()),
        }
    }

    /// Create an empty container with the storage type of `index`, owned by
    /// the current lexical value scope, and return its C lvalue. Activation
    /// containers and call-boundary copies use this storage.
    pub(super) fn new_container(&mut self, index: usize) -> Result<String, String> {
        self.new_container_in(index, None)
    }

    /// Create activation container `index` owned by the lexical value scope,
    /// or by slot `slot` of the shared activation frame `frame`, whose next
    /// two slots hold its contents and shape change markers (other processes
    /// sharing the container wait on them).
    pub(super) fn new_container_in(
        &mut self,
        index: usize,
        frame: Option<(&str, u32)>,
    ) -> Result<String, String> {
        let container = self
            .ctx
            .model
            .containers
            .get(index)
            .ok_or("container declaration is out of bounds")?;
        let (ty, _, destroy) = super::super::containers::activation_storage(container, "")?;
        let pointer = self.scalar(
            &format!("{ty}*"),
            match frame {
                Some((frame, slot)) => format!(
                    "({ty}*)llg_frame_capture_object({frame}, {slot}u, sizeof({ty}), {destroy})"
                ),
                None => format!(
                    "({ty}*)llg_value_scope_object(llg_value_scope_begin_object(sizeof({ty}), {destroy}))"
                ),
            },
        );
        let target = format!("(*{pointer})");
        let (_, init, _) = super::super::containers::activation_storage(container, &target)?;
        for line in init.lines() {
            self.line(line.trim());
        }
        if let Some((frame, slot)) = frame {
            self.line(format!(
                "{target}.contents_dependency = llg_frame_value_address({frame}, {}u);",
                slot + 1
            ));
            self.line(format!(
                "{target}.shape_dependency = llg_frame_value_address({frame}, {}u);",
                slot + 2
            ));
            self.line(format!("{target}.notify = llg_dependency_notify;"));
        }
        // A fixed-array view starts with its declared default elements.
        if let Some(start) = super::super::containers::fixed_view_start(container, &target) {
            self.line(start);
        }
        Ok(target)
    }
}

fn operand(
    frame: &mut Frame<'_, '_>,
    values: &mut Vec<Value>,
    expression: &IrExpr,
) -> Result<super::super::context::RenderedExpr, String> {
    let value = frame.expression(expression)?;
    let result = super::super::context::RenderedExpr {
        code: value.code.clone(),
        width: value.width,
        signed: value.signed,
        fill: value.fill,
    };
    values.push(value);
    Ok(result)
}
fn zero_operand(frame: &mut Frame<'_, '_>, values: &mut Vec<Value>) -> String {
    let value = frame.value("sv4_from_u64(0, 32, 1)".to_owned(), 32, true);
    let code = value.code.clone();
    values.push(value);
    code
}
fn key_operand(
    frame: &mut Frame<'_, '_>,
    strings: &mut Vec<NativeValue>,
    text: &IrStringExpr,
) -> Result<String, String> {
    let value = frame.string(text)?;
    let code = value.code();
    strings.push(value);
    Ok(code)
}
fn text_operand(
    frame: &mut Frame<'_, '_>,
    strings: &mut Vec<NativeValue>,
    text: &IrStringExpr,
) -> Result<String, String> {
    let value = frame.string(text)?;
    let code = value.take_string();
    strings.push(value);
    Ok(code)
}
fn indices(
    frame: &mut Frame<'_, '_>,
    values: &mut Vec<Value>,
    items: &[IrExpr],
) -> Result<String, String> {
    let mut codes = Vec::new();
    for item in items {
        codes.push(operand(frame, values, item)?.code);
    }
    Ok(if codes.is_empty() {
        "NULL".to_owned()
    } else {
        format!("(const sv4_t[]){{ {} }}", codes.join(", "))
    })
}
pub(super) fn stream_selector(
    frame: &mut Frame<'_, '_>,
    values: &mut Vec<Value>,
    selector: Option<&IrStreamSelector>,
) -> Result<(i32, String, String), String> {
    Ok(match selector {
        None => (0, zero_operand(frame, values), zero_operand(frame, values)),
        Some(IrStreamSelector::Index(index)) => (
            1,
            operand(frame, values, index)?.code,
            zero_operand(frame, values),
        ),
        Some(IrStreamSelector::Range { left, right }) => (
            2,
            operand(frame, values, left)?.code,
            operand(frame, values, right)?.code,
        ),
        Some(IrStreamSelector::Indexed {
            base,
            width,
            negative,
        }) => (
            if *negative { 4 } else { 3 },
            operand(frame, values, base)?.code,
            operand(frame, values, width)?.code,
        ),
    })
}
impl Frame<'_, '_> {
    pub(super) fn container_indices(
        &mut self,
        expressions: &[IrExpr],
    ) -> Result<(String, Vec<Value>), String> {
        let mut values = Vec::new();
        let codes = indices(self, &mut values, expressions)?;
        Ok((codes, values))
    }
    pub(super) fn container_expression(
        &mut self,
        operation: &IrContainerExpr,
        expression: &IrExpr,
    ) -> Result<Value, String> {
        if self.read_only_callback
            && matches!(
                operation,
                IrContainerExpr::QueuePopFront(_)
                    | IrContainerExpr::QueuePopBack(_)
                    | IrContainerExpr::AssocTraverse { .. }
                    | IrContainerExpr::AssocTraverseString { .. }
                    | IrContainerExpr::AssocTraverseStringLocal { .. }
            )
        {
            return Err(pending("mutating container query in a read-only callback"));
        }
        if let IrContainerExpr::QueuePopFront(index) | IrContainerExpr::QueuePopBack(index) =
            operation
        {
            if self.ctx.model.containers[*index].element.is_real() {
                let back = matches!(operation, IrContainerExpr::QueuePopBack(_));
                let name = self.container_name(*index)?;
                return Ok(self.value(
                    format!("llg_queue_value_pop_real(&{name}, {})", i32::from(back)),
                    0,
                    false,
                ));
            }
        }
        if let IrContainerExpr::QueueFront(index)
        | IrContainerExpr::QueueBack(index)
        | IrContainerExpr::QueuePopFront(index)
        | IrContainerExpr::QueuePopBack(index) = operation
        {
            if !self.ctx.model.containers[*index].element.is_packed() {
                return Err(pending("non-packed queue endpoint/pop expressions"));
            }
        }
        if let IrContainerExpr::QueuePopFront(index) | IrContainerExpr::QueuePopBack(index) =
            operation
        {
            let result = self.reserve(expression.width, expression.signed);
            let side = if matches!(operation, IrContainerExpr::QueuePopFront(_)) {
                "front"
            } else {
                "back"
            };
            let name = self.container_name(*index)?;
            self.line(format!(
                "llg_queue_pop_{side}_into(&{name}, &{});",
                result.code
            ));
            return Ok(result);
        }
        let mut values = Vec::new();
        let mut strings = Vec::new();
        if let IrContainerExpr::BitStream(stream) = operation {
            let bits = self.bit_stream(stream, &mut values, &mut strings)?;
            let result = self.reserve(expression.width, expression.signed);
            self.line(format!(
                "llg_bitstream_value_to(&{}, &{bits});",
                result.code
            ));
            self.line(format!("llg_bitstream_destroy(&{bits});"));
            for value in values {
                self.discard(value);
            }
            for value in strings {
                self.native_discard(value);
            }
            return Ok(result);
        }
        let result = match expressions::render(self, operation, &mut values, &mut strings)? {
            expressions::Rendered::Value(code) => {
                self.value(code, expression.width, expression.signed)
            }
            expressions::Rendered::Int(word)
                if (expression.width, expression.signed) == (32, true) =>
            {
                self.word_value(&word, 32, true)
            }
            expressions::Rendered::Int(word) => self.value(
                format!("sv4_from_u64((uint64_t)({word}), 32, 1)"),
                expression.width,
                expression.signed,
            ),
        };
        for value in values {
            self.discard(value);
        }
        for value in strings {
            self.native_discard(value);
        }
        Ok(result)
    }
    pub(super) fn container_statement(
        &mut self,
        operation: &IrContainerStmt,
    ) -> Result<(), String> {
        if self.update_mark(operation)? {
            return Ok(());
        }
        // The statement ends here, so the value's observers learn of the
        // change now (`publish_touches`).
        if let IrContainerStmt::TouchValue { value, container } = operation {
            let slot = self
                .value_slots
                .get(container)
                .cloned()
                .ok_or("a value touch names no bound alias of the value")?;
            self.line(format!("llg_native_ref_slot_stored({slot});"));
            return self.note_ref_store(*value);
        }
        if let IrContainerStmt::Declare(container) = operation {
            if !self.ctx.model.containers[*container].activation {
                return Err("only activation containers are declared lexically".to_owned());
            }
            let target = self.new_container(*container)?;
            self.containers.insert(*container, target);
            self.vpi_auto_bind(VpiAutoKey::Container(*container));
            return Ok(());
        }
        if let IrContainerStmt::BindElement {
            root,
            items,
            container,
            live,
        } = operation
        {
            if matches!(root, IrValueItemRoot::Value(_)) {
                return Err("a nested element alias needs an element locator".to_owned());
            }
            let storage = &self.ctx.model.containers[*container];
            let (ty, _, _) = super::super::containers::activation_storage(storage, "")?;
            let nested = if matches!(storage.kind, IrContainerKind::Associative { .. }) {
                "llg_nested_assoc"
            } else {
                "llg_nested_seq"
            };
            // The alias publishes through `TouchContents` once the change
            // is complete, not at the locator.
            let touches = self.pending_touches.len();
            let slot = match root {
                IrValueItemRoot::Element(element) if items.is_empty() => {
                    format!("(llg_value_t*){}", self.chandle(element)?)
                }
                _ => self.value_item_root(root, items, true)?,
            };
            self.pending_touches.truncate(touches);
            // An array nested in a native value's item: its change publishes
            // through `TouchValue`, which needs the item.
            let slot = match root {
                IrValueItemRoot::Element(element) if element.located_native_root().is_some() => {
                    let slot = self.scalar("llg_value_t*", slot);
                    self.value_slots.insert(*container, slot.clone());
                    slot
                }
                _ => slot,
            };
            // A live alias forwards its changes to the waiters of the
            // container whose element it binds until it is unpinned.
            let owner = match (live, root) {
                (true, IrValueItemRoot::Element(element)) => Some(
                    self.container_name(
                        element
                            .located_container()
                            .ok_or("a live alias needs a container element")?,
                    )?,
                ),
                (true, _) => return Err("a live alias needs a container element".to_owned()),
                (false, _) => None,
            };
            let suffix = if owner.is_some() { "_live" } else { "" };
            let pin = self.scalar(
                &format!("{nested}_t**"),
                format!("({nested}_t**)llg_value_scope_object(llg_value_scope_begin_object(sizeof({nested}_t*), {nested}_unpin{suffix}))"),
            );
            let bind = match owner {
                Some(owner) => format!(
                    "{nested}_bind_live({slot}, {pin}, {owner}.contents_dependency, {owner}.notify)"
                ),
                None => format!("{nested}_bind({slot}, {pin})"),
            };
            let storage = self.scalar(&format!("{ty}*"), format!("({ty}*){bind}"));
            // A statement may stage an alias it does not read: a constant
            // `$size` of a fixed level below the element.
            self.line(format!("(void){storage};"));
            self.containers.insert(*container, format!("(*{storage})"));
            return Ok(());
        }
        if let IrContainerStmt::SharedDeclare(container) = operation {
            if !self.ctx.model.containers[*container].activation {
                return Err("only activation containers are declared lexically".to_owned());
            }
            let owner = self.scalar(
                "llg_frame_t**",
                "(llg_frame_t**)llg_value_scope_object(llg_value_scope_begin_object(sizeof(llg_frame_t*), llg_owned_frame_drop))"
                    .to_owned(),
            );
            self.line(format!("*{owner} = llg_frame_new(3ULL);"));
            let target = self.new_container_in(*container, Some((&format!("*{owner}"), 0)))?;
            self.containers.insert(*container, target);
            self.shared_cells.insert(
                crate::sim::ir::shared_container_capture_name(*container),
                (format!("(*{owner})"), 0),
            );
            self.vpi_auto_bind(VpiAutoKey::Container(*container));
            return Ok(());
        }
        let mut values = Vec::new();
        let mut strings = Vec::new();
        let code = statements::render(self, operation, &mut values, &mut strings)?;
        match operation {
            IrContainerStmt::Nonblocking { .. }
            | IrContainerStmt::ContainerNonblocking { .. }
            | IrContainerStmt::RealColumnAssign { nba: true, .. } => self.queue_update(code),
            _ => self.line(code),
        }
        for value in values {
            self.discard(value);
        }
        for value in strings {
            self.native_discard(value);
        }
        Ok(())
    }
}
/// Runtime whole-container copy for the storage type of `container`.
pub(in crate::sim::emit_c) fn copy_function(
    container: &crate::sim::ir::IrContainer,
) -> &'static str {
    match (container.element.is_packed(), &container.kind) {
        (false, IrContainerKind::Dynamic) => "llg_dyn_value_copy",
        (false, IrContainerKind::Queue { .. }) => "llg_queue_value_copy",
        (false, IrContainerKind::Associative { .. }) => "llg_assoc_value_copy",
        (true, IrContainerKind::Dynamic) => "llg_dyn_copy",
        (true, IrContainerKind::Queue { .. }) => "llg_queue_copy",
        (true, IrContainerKind::Associative { .. }) => "llg_assoc_copy",
    }
}

fn prefix(kind: &IrContainerKind) -> &'static str {
    match kind {
        IrContainerKind::Dynamic => "llg_dyn",
        IrContainerKind::Queue { .. } => "llg_queue",
        IrContainerKind::Associative { .. } => "llg_assoc",
    }
}

fn method_code(method: IrContainerMethod) -> &'static str {
    match method {
        IrContainerMethod::Find => "LLG_CONTAINER_METHOD_FIND",
        IrContainerMethod::FindIndex => "LLG_CONTAINER_METHOD_FIND_INDEX",
        IrContainerMethod::FindFirst => "LLG_CONTAINER_METHOD_FIND_FIRST",
        IrContainerMethod::FindFirstIndex => "LLG_CONTAINER_METHOD_FIND_FIRST_INDEX",
        IrContainerMethod::FindLast => "LLG_CONTAINER_METHOD_FIND_LAST",
        IrContainerMethod::FindLastIndex => "LLG_CONTAINER_METHOD_FIND_LAST_INDEX",
        IrContainerMethod::Min => "LLG_CONTAINER_METHOD_MIN",
        IrContainerMethod::Max => "LLG_CONTAINER_METHOD_MAX",
        IrContainerMethod::Unique => "LLG_CONTAINER_METHOD_UNIQUE",
        IrContainerMethod::UniqueIndex => "LLG_CONTAINER_METHOD_UNIQUE_INDEX",
        IrContainerMethod::Sort => "LLG_CONTAINER_METHOD_SORT",
        IrContainerMethod::RSort => "LLG_CONTAINER_METHOD_RSORT",
        IrContainerMethod::Reverse => "LLG_CONTAINER_METHOD_REVERSE",
        IrContainerMethod::Shuffle => "LLG_CONTAINER_METHOD_SHUFFLE",
    }
}
