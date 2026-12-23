//! Runtime-owned semaphore/mailbox handles and explicitly transferred messages.
use super::native::{NativeKind, NativeValue};
use super::*;

// Only leaf operands are evaluated during preparation. The message constructor
// is emitted at the consuming runtime boundary, after every user expression.
struct Message {
    code: String,
    numeric: Vec<Value>,
    native: Vec<NativeValue>,
}

/// The receiver of a method of a synchronization object.
struct Receiver {
    code: String,
    /// What a null receiver fails, and the site, as C literals.
    failure: Option<(&'static str, String)>,
}

impl std::fmt::Display for Receiver {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.code)
    }
}

impl Frame<'_, '_> {
    pub(super) fn mailbox_handle(&mut self, expression: &IrMailboxExpr) -> Result<String, String> {
        Ok(match expression {
            IrMailboxExpr::Null => "NULL".to_owned(),
            IrMailboxExpr::Read(handle) => self.chandle(handle)?,
            IrMailboxExpr::New { bound, element } => {
                if self.read_only_callback {
                    return Err(pending("mailbox construction in read-only callbacks"));
                }
                let bound = self.expression(bound)?;
                let (kind, width, signed, two_state, shortreal) = match element {
                    IrMailboxElement::Untyped => (4, 0, false, false, false),
                    IrMailboxElement::Packed {
                        width,
                        signed,
                        two_state,
                    } => (0, *width, *signed, *two_state, false),
                    IrMailboxElement::Real { shortreal } => (1, 0, false, false, *shortreal),
                    IrMailboxElement::String => (2, 0, false, false, false),
                    IrMailboxElement::Handle => (3, 0, false, false, false),
                    IrMailboxElement::Value { type_id } => {
                        let handle = self.scalar(
                            "void*",
                            format!("llg_mailbox_new_value({}, UINT64_C({type_id}))", bound.code),
                        );
                        self.discard(bound);
                        return Ok(handle);
                    }
                };
                let handle = self.scalar(
                    "void*",
                    format!(
                        "llg_mailbox_new({}, {kind}, {width}, {}, {}, {})",
                        bound.code,
                        u8::from(signed),
                        u8::from(two_state),
                        u8::from(shortreal)
                    ),
                );
                self.discard(bound);
                handle
            }
        })
    }

    fn mailbox_message(&mut self, value: &IrMailboxValue) -> Result<Message, String> {
        let mut message = Message {
            code: String::new(),
            numeric: Vec::new(),
            native: Vec::new(),
        };
        message.code = match value {
            IrMailboxValue::Typed { type_id, value } => {
                let mut message = self.mailbox_message(value)?;
                message.code = format!(
                    "llg_mailbox_typed_value({}, UINT64_C({type_id}))",
                    message.code
                );
                return Ok(message);
            }
            IrMailboxValue::Packed { value, two_state } => {
                let value = self.expression(value)?;
                let code = format!(
                    "llg_mailbox_value_packed({}, {}, {}, {})",
                    value.code,
                    value.width,
                    u8::from(value.signed),
                    u8::from(*two_state)
                );
                message.numeric.push(value);
                code
            }
            IrMailboxValue::StringLiteral(value) => {
                let value = self.expression(value)?;
                let code = format!(
                    "llg_mailbox_value_string_literal({}, {})",
                    value.code, value.width
                );
                message.numeric.push(value);
                code
            }
            IrMailboxValue::Real { value, shortreal } => {
                let value = self.expression(value)?;
                let code = format!(
                    "llg_mailbox_value_real({}, {})",
                    value.real(),
                    u8::from(*shortreal)
                );
                message.numeric.push(value);
                code
            }
            IrMailboxValue::String(value) => {
                let value = self.string(value)?;
                let code = format!("llg_mailbox_value_string({})", value.take_string());
                message.native.push(value);
                code
            }
            IrMailboxValue::Handle(value) => {
                format!("llg_mailbox_value_handle({})", self.chandle(value)?)
            }
            IrMailboxValue::Native { value, type_id } => format!(
                "llg_mailbox_value_native({}, UINT64_C({type_id}))",
                self.native_value_read(*value)?
            ),
        };
        Ok(message)
    }

    fn release_message_operands(&mut self, message: Message) {
        for value in message.numeric {
            self.discard(value);
        }
        for value in message.native {
            self.native_discard(value);
        }
    }

    fn mailbox_destination(&mut self, target: &IrMailboxTarget) -> Result<String, String> {
        Ok(match target {
            IrMailboxTarget::AtDelivery(target) => {
                let target = self.mailbox_destination(target)?;
                format!("llg_mailbox_delivery_target({target})")
            }
            IrMailboxTarget::Typed { type_id, target } => {
                let target = self.mailbox_destination(target)?;
                format!("llg_mailbox_typed_target({target}, UINT64_C({type_id}))")
            }
            IrMailboxTarget::Ref { addr } => {
                format!("llg_mailbox_target_ref({})", self.reference_address(addr)?)
            }
            IrMailboxTarget::Packed {
                addr,
                width,
                signed,
                two_state,
            } => {
                let binding = self.address(addr)?;
                if binding.width != *width {
                    return Err("mailbox target width mismatch".to_owned());
                }
                format!(
                    "llg_mailbox_target_packed({}, {width}, {}, {})",
                    binding.address,
                    u8::from(*signed),
                    u8::from(*two_state)
                )
            }
            IrMailboxTarget::Real { addr, shortreal } => {
                let binding = self.address(addr)?;
                if binding.width != 0 {
                    return Err("mailbox real target is not real storage".to_owned());
                }
                format!(
                    "llg_mailbox_target_real({}, {})",
                    binding.address,
                    u8::from(*shortreal)
                )
            }
            IrMailboxTarget::String { addr } => format!(
                "llg_mailbox_target_string({})",
                self.native_address(addr, NativeKind::String)?.address
            ),
            IrMailboxTarget::Handle { addr } => {
                // The runtime publishes a changed handle when it writes the
                // destination (SV 9.4.2), at the put for a destination
                // written at delivery (decision AB-O3).
                let slot = self.native_address(addr, NativeKind::Chandle)?.address;
                let marker = self.handle_ref_marker(addr, &slot)?;
                if marker == "NULL" {
                    format!("llg_mailbox_target_handle({slot})")
                } else {
                    format!(
                        "llg_mailbox_published_target(llg_mailbox_target_handle({slot}), {marker})"
                    )
                }
            }
            IrMailboxTarget::Native { value, type_id } => format!(
                "llg_mailbox_target_native({}, UINT64_C({type_id}))",
                self.native_value_address(*value)?
            ),
        })
    }

    pub(super) fn mailbox_query(
        &mut self,
        query: &IrObjectQuery,
        expression: &IrExpr,
    ) -> Result<Value, String> {
        let cancellation_mark = self.cancellation_mark();
        use IrObjectQuery::*;
        if self.read_only_callback && !matches!(query, MailboxEq(..) | MailboxNum(..)) {
            return Err(pending("synchronization mutation in read-only callbacks"));
        }
        let code = match query {
            SemaphoreTryGet(handle, keys) => {
                let handle = self.receiver(handle)?;
                let keys = self.expression(keys)?;
                let status = self.method_value(
                    &handle,
                    "int32_t",
                    format!(
                        "llg_semaphore_try_get((llg_semaphore_t*){handle}, {})",
                        keys.code
                    ),
                );
                self.discard(keys);
                status
            }
            MailboxNum(handle) => {
                let handle = self.receiver(handle)?;
                let length = self.method_value(
                    &handle,
                    "uint64_t",
                    format!("llg_mailbox_num((llg_mailbox_t*){handle})"),
                );
                length
            }
            MailboxEq(left, right) => {
                let left = self.mailbox_handle(left)?;
                let right = self.mailbox_handle(right)?;
                format!("({left} == {right})")
            }
            MailboxTryPut { mailbox, value } => {
                let handle = self.receiver(mailbox)?;
                let message = self.mailbox_message(value)?;
                let status = self.method_value(
                    &handle,
                    "int32_t",
                    format!(
                        "llg_mailbox_try_put_value((llg_mailbox_t*){handle}, {})",
                        message.code
                    ),
                );
                self.release_message_operands(message);
                status
            }
            MailboxTryGet {
                mailbox,
                target,
                peek,
            } => {
                let handle = self.receiver(mailbox)?;
                let target = self.mailbox_destination(target)?;
                let status = self.method_value(
                    &handle,
                    "int32_t",
                    format!(
                        "llg_mailbox_try_get_value((llg_mailbox_t*){handle}, {target}, {})",
                        u8::from(*peek)
                    ),
                );
                status
            }
            _ => return Err(pending("object query ownership contract")),
        };
        // Identity comparisons are one-bit unsigned; method statuses are
        // signed `int` (Annex G.4). The value carries the expression's sign.
        let code = if expression.signed {
            format!("sv4_from_i64((int64_t)({code}), {})", expression.width)
        } else {
            format!("sv4_from_u64((uint64_t)({code}), {}, 0)", expression.width)
        };
        let result = self.value(code, expression.width, expression.signed);
        self.cancellation_check_covering(cancellation_mark)?;
        Ok(result)
    }

    /// The receiver of a method of a synchronization object, evaluated once.
    fn receiver(&mut self, handle: &IrChandleExpr) -> Result<Receiver, String> {
        let (handle, failure) = match handle {
            IrChandleExpr::RequiredSynchronization {
                handle,
                object,
                site,
            } => {
                let failure = match object {
                    IrSynchronization::Mailbox => "null mailbox handle access",
                    IrSynchronization::Semaphore => "null semaphore handle access",
                };
                (handle.as_ref(), Some((failure, c_string_literal(site))))
            }
            handle => (handle, None),
        };
        let handle = self.chandle(handle)?;
        Ok(Receiver {
            code: self.scalar("void*", handle),
            failure,
        })
    }

    /// Report a null receiver (SV 8.4) and leave; where code cannot leave,
    /// the C expression that stands for the method of one.
    fn test_receiver(&mut self, receiver: &Receiver) -> Option<String> {
        let report = receiver
            .failure
            .as_ref()
            .filter(|_| !self.quiet_receivers)
            .map(|(failure, site)| format!("llg_rt_failed_access(\"{failure}\", {site})"));
        match (self.failed_access_exit(), report) {
            (Some(exit), Some(report)) => {
                self.line(format!(
                    "if (LLG_CO_UNLIKELY(!{receiver})) {{ {report}; {} }}",
                    exit.leave()
                ));
                None
            }
            (_, Some(report)) => Some(format!("({report}, 0)")),
            (_, None) => Some("0".to_owned()),
        }
    }

    /// The value of `call`, a method of `receiver`.
    fn method_value(&mut self, receiver: &Receiver, ty: &str, call: String) -> String {
        let code = match self.test_receiver(receiver) {
            Some(otherwise) => format!("LLG_CO_LIKELY({receiver}) ? {call} : {otherwise}"),
            None => call,
        };
        self.scalar(ty, code)
    }

    /// The statement `call`, a method of `receiver`.
    fn method_statement(&mut self, receiver: &Receiver, call: &str) {
        let code = match self.test_receiver(receiver) {
            Some(otherwise) => {
                format!("if (LLG_CO_LIKELY({receiver})) {call}; else (void){otherwise};")
            }
            None => format!("{call};"),
        };
        self.line(code);
    }

    /// The blocking method `arm` of `receiver`.
    fn await_method(
        &mut self,
        operation: SuspensionOperation,
        receiver: &Receiver,
        arm: String,
    ) -> Result<(), String> {
        match &receiver.failure {
            Some((failure, site)) => self.await_handle_arm(operation, &arm, failure, site),
            None => self.await_arm(operation, arm),
        }
    }

    pub(super) fn mailbox_statement(&mut self, statement: &IrObjectStmt) -> Result<(), String> {
        let cancellation_mark = self.cancellation_mark();
        use IrObjectStmt::*;
        if self.read_only_callback {
            return Err(pending("synchronization statements in read-only callbacks"));
        }
        match statement {
            SemaphorePut(receiver, keys) | SemaphoreGet(receiver, keys) => {
                let receiver = self.receiver(receiver)?;
                let keys = self.expression(keys)?;
                if matches!(statement, SemaphorePut(..)) {
                    let call = format!(
                        "llg_semaphore_put((llg_semaphore_t*){receiver}, {})",
                        keys.code
                    );
                    self.method_statement(&receiver, &call);
                } else {
                    self.await_method(
                        SuspensionOperation::SemaphoreGet,
                        &receiver,
                        format!(
                            "llg_arm_semaphore_get(self, (llg_semaphore_t*){receiver}, {})",
                            keys.code
                        ),
                    )?;
                }
                self.discard(keys);
            }
            // A mailbox handle is a class handle: rebinding it publishes the
            // change waits on `m` or `m.num()` observe (SV 9.4.2).
            MailboxAssign(index, value) if self.static_initialization => {
                let value = self.mailbox_handle(value)?;
                let name = &self.ctx.model.objects[*index].c_name;
                self.line(format!("{name} = {value};"));
            }
            MailboxAssign(index, value) => {
                let value = self.mailbox_handle(value)?;
                let name = &self.ctx.model.objects[*index].c_name;
                self.line(format!(
                    "{{ void *_llg_handle = {value}; if (_llg_handle != {name}) {{ void *_llg_previous = {name}; {name} = _llg_handle; llg_handle_changed(&{name}_llg_dep, (void* const*)&{name}, _llg_previous); }} }}"
                ));
            }
            MailboxAssignLocal(name, value) if self.class_handle_property(name).is_some() => {
                let Some(access) = self.class_handle_property(name) else {
                    unreachable!("guarded above");
                };
                let IrNativeAccessKind::ClassField { class, field } = access.kind else {
                    unreachable!("class handle properties are class fields");
                };
                let receiver = self.chandle(&access.receiver)?;
                let receiver = self.scalar("void*", receiver);
                let value = self.mailbox_handle(value)?;
                self.line(format!(
                    "llg_class_handle_store({receiver}, {class}, {field}, {value});"
                ));
            }
            MailboxAssignLocal(name, value) => {
                let target = self.native_lookup(name, NativeKind::Chandle)?;
                let value = self.mailbox_handle(value)?;
                if let Some(marker) = self.handle_store_marker(name) {
                    self.line(format!(
                        "{{ void *_llg_handle = {value}; if (*({0}) != _llg_handle) {{ void *_llg_previous = *({0}); *({0}) = _llg_handle; llg_handle_changed({marker}, (void* const*)({0}), _llg_previous); }} }}",
                        target.address
                    ));
                } else {
                    self.line(format!("*({}) = {value};", target.address));
                }
            }
            MailboxPut(_, mailbox, value, attempt)
            | MailboxPutLocal(_, mailbox, value, attempt) => {
                self.mailbox_put(mailbox, value, *attempt)?;
            }
            MailboxTryPut(_, mailbox, value) | MailboxTryPutLocal(_, mailbox, value) => {
                self.mailbox_put(mailbox, value, true)?;
            }
            MailboxGet(_, mailbox, target, peek)
            | MailboxGetLocal(_, mailbox, target, peek)
            | MailboxTryGet(_, mailbox, target, peek)
            | MailboxTryGetLocal(_, mailbox, target, peek) => {
                let mailbox = self.receiver(mailbox)?;
                let target_ir = target;
                let target = self.mailbox_destination(target)?;
                if matches!(statement, MailboxTryGet(..) | MailboxTryGetLocal(..)) {
                    let call = format!(
                        "(void)llg_mailbox_try_get_value((llg_mailbox_t*){mailbox}, {target}, {})",
                        u8::from(*peek)
                    );
                    self.method_statement(&mailbox, &call);
                } else {
                    self.await_method(SuspensionOperation::MailboxGet, &mailbox, format!(
                            "llg_arm_mailbox_get_value(self, (llg_mailbox_t*){mailbox}, {target}, {})",
                            u8::from(*peek)
                        ))?;
                    // A destination that is not written at delivery is
                    // written on resume, so the write lands in live storage
                    // (SIM-017).
                    if !matches!(target_ir, IrMailboxTarget::AtDelivery(_)) {
                        self.line(format!("llg_mailbox_delivery_take(self, {target});"));
                    }
                }
            }
            _ => return Err(pending("object statement ownership contract")),
        }
        self.cancellation_check_covering(cancellation_mark)
    }

    fn mailbox_put(
        &mut self,
        mailbox: &IrChandleExpr,
        value: &IrMailboxValue,
        attempt: bool,
    ) -> Result<(), String> {
        let mailbox = self.receiver(mailbox)?;
        let message = self.mailbox_message(value)?;
        if attempt {
            let call = format!(
                "(void)llg_mailbox_try_put_value((llg_mailbox_t*){mailbox}, {})",
                message.code
            );
            self.method_statement(&mailbox, &call);
        } else {
            self.await_method(
                SuspensionOperation::MailboxPut,
                &mailbox,
                format!(
                    "llg_arm_mailbox_put_value(self, (llg_mailbox_t*){mailbox}, {})",
                    message.code
                ),
            )?;
        }
        self.release_message_operands(message);
        Ok(())
    }
}
