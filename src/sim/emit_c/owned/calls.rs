//! Suspendable calls exchange arguments through caller-owned callee frames;
//! registered scopes remain responsible for payload cleanup and copy-out.

use super::native::{NativeKind, NativeValue};
use super::streaming::CapturedAssignment;
use super::*;
use crate::sim::ir::{
    IrContainerKind, IrElementRefKind, IrElementRoot, IrElementStep, IrRefCompanion,
};

/// An output/inout copy-out target, bound at the call or resolved at copy-out.
enum CopyOutTarget<'l> {
    Bound(CapturedAssignment),
    AtCopyOut(&'l IrLhs),
}

pub(super) enum CallValue {
    Numeric(Value),
    Native(NativeValue),
}

impl Frame<'_, '_> {
    fn coroutine_call(
        &mut self,
        function_index: usize,
        function: &IrFunc,
        parameters: &[String],
    ) -> Result<(), String> {
        if function.ret.is_some() || function.ret_string || function.ret_chandle {
            return Err("a suspendable subprogram cannot return a value".to_owned());
        }
        let frame_type = format!("{}_frame_t", function.c_name);
        let slot = self.take_call_slot(function_index, &frame_type)?;
        let mut arena_storage = None;
        let child = match slot.mechanism {
            crate::sim::execution::CallMechanism::Polled { .. } => {
                format!("F->{}", slot.path)
            }
            crate::sim::execution::CallMechanism::Anchored => {
                format!("F->{}.f", slot.path)
            }
            crate::sim::execution::CallMechanism::Arena => {
                let storage = self.declare("llg_co_anchor_t*", "arena_call", "NULL".to_owned());
                self.line(format!(
                    "LLG_CO_ARENA_ENTER(ch, &{}_desc, {storage});",
                    function.c_name
                ));
                arena_storage = Some(storage.clone());
                format!("(*({frame_type}*)LLG_CO_ANCHOR_FRAME({storage}))")
            }
        };
        if slot.mechanism != crate::sim::execution::CallMechanism::Arena {
            self.line("#ifdef LLG_CO_DEBUG");
            self.line(format!(
                "LLG_CO_DEBUG_POISON_FRAME(&{child}, sizeof({child}));"
            ));
            self.line("#endif");
        }
        let fields = super::super::model::owned_frame_param_fields(function);
        if fields.len() != parameters.len() {
            return Err("coroutine call argument layout mismatch".to_owned());
        }
        for ((_, name), value) in fields.iter().zip(parameters) {
            self.line(format!("{child}.{name} = {value};"));
        }
        match slot.mechanism {
            crate::sim::execution::CallMechanism::Polled { .. } => self.line(format!(
                "LLG_CO_CALL(co, ch, {}, {}, &{child}.co);",
                slot.resume, function.c_name
            )),
            crate::sim::execution::CallMechanism::Anchored => self.line(format!(
                "LLG_CO_CALL_ANCHOR(co, ch, {}, &{}_desc, &F->{}.an);",
                slot.resume, function.c_name, slot.path
            )),
            crate::sim::execution::CallMechanism::Arena => {
                let storage = arena_storage
                    .ok_or_else(|| "arena coroutine call lost its anchor slot".to_owned())?;
                self.line(format!(
                    "LLG_CO_CALL_ARENA(co, ch, {}, &{}_desc, {storage});",
                    slot.resume, function.c_name
                ));
            }
        }
        Ok(())
    }

    /// Suspendable class virtual call (SIM-011) or virtual-interface call
    /// (SIM-012): the slot's or method's arena-dispatch helper selects the
    /// implementation from the receiver evaluated at the call, so a later
    /// rebinding of the receiver variable cannot change the running
    /// activation's `this` or interface instance. A suspending implementation
    /// gets an arena frame entered here; any other ran as a plain call and
    /// the helper returned NULL.
    fn dispatch_coroutine_call(
        &mut self,
        function_index: usize,
        function: &IrFunc,
        virtual_call: Option<&IrVirtualCall>,
        parameters: &[String],
    ) -> Result<(), String> {
        if function.ret.is_some() || function.ret_string || function.ret_chandle {
            return Err("a suspendable subprogram cannot return a value".to_owned());
        }
        let helper = match virtual_call {
            Some(call) => format!("llg_vif_co_enter_{}_{}", call.interface, call.method),
            None => format!(
                "llg_class_co_enter_{}",
                function
                    .virtual_slot
                    .ok_or_else(|| "virtual call has no slot".to_owned())?
            ),
        };
        let slot = self.take_call_slot(function_index, "llg_co_anchor_t")?;
        if slot.mechanism != crate::sim::execution::CallMechanism::Arena {
            return Err(format!(
                "suspendable virtual call site {} is not an arena call",
                slot.resume
            ));
        }
        let storage = self.declare("llg_co_anchor_t*", "arena_call", "NULL".to_owned());
        let mut arguments = vec!["ch".to_owned()];
        arguments.extend(parameters.iter().cloned());
        self.line(format!("{storage} = {helper}({});", arguments.join(", ")));
        self.line(format!("if ({storage}) {{"));
        self.line(format!(
            "LLG_CO_CALL_ARENA(co, ch, {}, {storage}->desc, {storage});",
            slot.resume
        ));
        self.line("}");
        Ok(())
    }

    /// Arena call from a recursive subprogram's coroutine into its own
    /// component. `parameters` are the callee's plain parameters in order,
    /// with packed inputs as by-value descriptors for a static callee frame.
    /// The result destination is caller storage that survives the resume: a
    /// temporary slot, a reserved native object or a frame-resident scalar.
    fn recursive_call(
        &mut self,
        function: &IrFunc,
        target: crate::sim::execution::CallTarget,
        parameters: Vec<String>,
        native_result: Option<NativeValue>,
    ) -> Result<Option<CallValue>, String> {
        use crate::sim::execution::CallTarget;
        let (result, destination) = if let Some(value) = native_result {
            let destination = value.address.clone();
            (Some(CallValue::Native(value)), Some(destination))
        } else if let Some(ty) = function.ret {
            if ty.width() == 0 {
                let name = self.scalar("double", "0.0".to_owned());
                let destination = format!("&{name}");
                (
                    Some(CallValue::Numeric(Value {
                        code: name,
                        width: 0,
                        signed: ty.signed(),
                        fill: None,
                        slot: None,
                        borrowed_address: None,
                        truth: false,
                        two_state: false,
                        shaped: false,
                    })),
                    Some(destination),
                )
            } else {
                let value = self.reserve(ty.width(), ty.signed());
                let destination = format!("&{}", value.code);
                (Some(CallValue::Numeric(value)), Some(destination))
            }
        } else {
            (None, None)
        };
        let storage = self.declare("llg_co_anchor_t*", "arena_call", "NULL".to_owned());
        match target {
            CallTarget::Static(callee) => {
                let name = &self.ctx.model.func(callee).c_name;
                let descriptor = format!("{name}_co_desc");
                let child = format!("(*({name}_co_frame_t*)LLG_CO_ANCHOR_FRAME({storage}))");
                self.line(format!("LLG_CO_ARENA_ENTER(ch, &{descriptor}, {storage});"));
                let fields = super::super::model::owned_frame_param_fields(function);
                if fields.len() != parameters.len() {
                    return Err("recursive call argument layout mismatch".to_owned());
                }
                for ((_, field), value) in fields.iter().zip(&parameters) {
                    self.line(format!("{child}.{field} = {value};"));
                }
                if let Some(destination) = destination {
                    self.line(format!("{child}._llg_result = {destination};"));
                }
                let resume = self.next_recursive_resume();
                self.line(format!(
                    "LLG_CO_CALL_ARENA(co, ch, {resume}, &{descriptor}, {storage});"
                ));
                // A synchronous resume never yields to the scheduler, so only a
                // callee that may disable makes this a cancellation point, as
                // for a plain call (see `call_target`).
                if !self.callee_may_disable(callee) {
                    self.cancellation_points -= 1;
                }
            }
            CallTarget::Virtual(_) | CallTarget::Interface(..) => {
                let helper = match target {
                    CallTarget::Interface(interface, method) => {
                        format!("llg_vif_co_enter_{interface}_{method}")
                    }
                    _ => format!(
                        "llg_class_co_enter_{}",
                        function
                            .virtual_slot
                            .ok_or_else(|| "virtual call has no slot".to_owned())?
                    ),
                };
                let mut arguments = vec!["ch".to_owned()];
                arguments.extend(parameters);
                arguments.extend(destination);
                self.line(format!("{storage} = {helper}({});", arguments.join(", ")));
                // A null anchor means the selected implementation already ran
                // as a plain call (or dispatch failed and wrote the default).
                self.line(format!("if ({storage}) {{"));
                let resume = self.next_recursive_resume();
                self.line(format!(
                    "LLG_CO_CALL_ARENA(co, ch, {resume}, {storage}->desc, {storage});"
                ));
                self.line("}");
            }
        }
        Ok(result)
    }

    #[cfg_attr(not(test), allow(dead_code))] // test-only entry point for owned-call boundary tests
    pub(super) fn call_values(
        &mut self,
        f: usize,
        args: &[IrCallArg],
        depth: IrDepth,
    ) -> Result<Option<CallValue>, String> {
        self.call_target(f, args, depth, None, false, None, None, None)
    }

    // The call shape (receiver, dispatch, interface call, DPI site) is the
    // IR call's own fields; bundling them would only rename the same tuple.
    #[allow(clippy::too_many_arguments)]
    fn call_target(
        &mut self,
        f: usize,
        args: &[IrCallArg],
        depth: IrDepth,
        receiver: Option<&IrChandleExpr>,
        virtual_dispatch: bool,
        virtual_call: Option<&IrVirtualCall>,
        dpi_site: Option<u32>,
        vpi_call: Option<u32>,
    ) -> Result<Option<CallValue>, String> {
        if !self.allow_calls {
            return Err(pending("subprogram calls in declaration initialization"));
        }
        let touches = self.pending_touches.len();
        let function = self.ctx.model.func(f);
        if model::inline_template(function) {
            return Err("template calls must select a specialization before C emission".to_owned());
        }
        if self.read_only_callback {
            return Err(pending("native or impure calls in evaluator callbacks"));
        }
        // A native return slot must precede the call mark: argument cleanup
        // must not invalidate the returned value, including aliased copyouts.
        let native_result = if function.ret_string {
            Some(self.native_temporary(NativeKind::String))
        } else if function.ret_chandle {
            Some(self.native_reserve(NativeKind::Chandle))
        } else {
            None
        };
        // A plain-form randomize feed (`IrFunc::rand_feed`) runs on a run of
        // this frame's temporaries. Its arguments own nothing (the receiver,
        // the status address and a constant site) and it ends its own scopes,
        // so its call needs no value-scope mark.
        let lean_feed = function.rand_feed.is_some()
            && !self.coroutine_functions.contains(&f)
            && !self
                .recursive_targets
                .contains(&crate::sim::execution::CallTarget::Static(f));
        let region = (!lean_feed).then(|| self.open_region("call_mark"));
        self.bindings.push();
        self.native_bindings.push();
        let mut parameters = Vec::new();
        let mut callee = function.c_name.clone();
        if let Some(call) = virtual_call {
            let receiver = self.chandle(&call.receiver)?;
            let required = self.scalar(
                "void*",
                format!(
                    "llg_vif_require({receiver}, {})",
                    super::c_string_literal(&call.site)
                ),
            );
            self.exit_on_failed_access(&format!("!{required}"));
            parameters.push(required);
            callee = format!("llg_vif_call_{}_{}", call.interface, call.method);
        } else if let Some(receiver) = receiver {
            parameters.push(self.chandle(receiver)?);
            if virtual_dispatch {
                let slot = function
                    .virtual_slot
                    .ok_or_else(|| "virtual call has no slot".to_owned())?;
                callee = format!("llg_class_dispatch_{slot}");
            }
        } else if function.receiver_class.is_some() {
            return Err("class method call has no receiver".to_owned());
        }
        // Tie retained queue-reference cells to the same lexical cleanup stack.
        // This covers normal return, named disable and nonlocal process exit.
        // A descriptor of a variable, local cell, fixed-array element or
        // forwarded formal retains no cell (only a container-element read
        // binds one, see `reference_argument_with_scopes`), so such calls
        // skip the scope.
        if args.iter().any(|arg| match arg {
            IrCallArg::RefAddr {
                width, lhs, read, ..
            } if *width != 0 => {
                !matches!(
                    lhs.as_ref(),
                    IrLhs::Whole(_)
                        | IrLhs::WholeRef { .. }
                        | IrLhs::ArrayElem { .. }
                        | IrLhs::Ref { .. }
                ) || matches!(read.kind(), IrExprKind::Container(_))
            }
            _ => false,
        }) {
            self.line("llg_ref_scope_begin_owned();");
        }
        // Coroutine frames hold argument descriptors; plain functions borrow
        // packed inputs by address (see `model::functions::func_param_fields`).
        // Class virtual dispatch to a slot with a suspending implementation
        // enters the selected implementation through its arena-dispatch
        // helper with the plain parameters (SIM-011).
        let dispatch_coroutine = match virtual_call {
            Some(call) => self
                .suspendable_interface_methods
                .contains(&(call.interface, call.method)),
            None => {
                virtual_dispatch
                    && function
                        .virtual_slot
                        .is_some_and(|slot| self.suspendable_slots.contains(&slot))
            }
        };
        let coroutine = !dispatch_coroutine && self.coroutine_functions.contains(&f);
        // A recursive coroutine enters its own component through the chain
        // arena (see `execution::recursion`): statically with the callee's
        // frame, dynamically through an arena-dispatch helper taking the
        // plain parameters.
        let recursive_target =
            crate::sim::execution::CallTarget::of_call(f, virtual_dispatch, virtual_call);
        let recursive =
            !coroutine && !dispatch_coroutine && self.recursive_targets.contains(&recursive_target);
        let by_value_inputs = coroutine
            || (recursive
                && matches!(
                    recursive_target,
                    crate::sim::execution::CallTarget::Static(_)
                ));
        let mut owners = Vec::new();
        let mut copyouts = Vec::new();
        let mut native_owners = Vec::new();
        let mut fixed_copyouts = Vec::new();
        let mut native_copyouts = Vec::new();
        // Persistent handles written through an output or ref operand and
        // their values before the call: a changed handle publishes its
        // change marker after the callee returns (SIM-007).
        let mut handle_publishes = Vec::new();
        let mut property_publishes = Vec::new();
        let mut event_copyouts = Vec::new();
        // Output and inout event formals bound to a `ref` event formal with
        // a marker parameter: the handle, its marker and its object before
        // the call.
        let mut event_formal_publishes = Vec::new();
        let mut container_copyouts = Vec::new();
        let mut string_copyouts = Vec::new();
        let mut real_copyouts = Vec::new();
        // The IR stores arguments in the C ABI order (addresses, inputs).
        // Evaluate this explicit order, never nested C argument expressions.
        let order = function
            .formals
            .iter()
            .enumerate()
            .filter(|(_, p)| p.is_address())
            .chain(
                function
                    .formals
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| !p.is_address()),
            );
        if args.len() != function.formals.len() {
            return Err("call arity mismatch".to_owned());
        }
        for ((index, formal), argument) in order.zip(args) {
            match argument {
                IrCallArg::FixedValue(value) => {
                    let shape = formal
                        .fixed_array
                        .ok_or("fixed operand requires descriptor formal")?;
                    let actual = if let IrFixedValue::Array(view) = value.as_ref() {
                        Some(self.fixed_view(view)?)
                    } else {
                        None
                    };
                    if formal.is_ref() {
                        parameters.push(actual.ok_or("fixed reference requires a storage view")?);
                    } else {
                        let storage = self.new_fixed_array(shape)?;
                        if matches!(formal.mode, IrFormalMode::Input | IrFormalMode::Inout) {
                            let source =
                                self.fixed_value(value, shape, self.ctx.model.array(shape).total)?;
                            self.line(format!(
                                "llg_fixed_array_copy({storage}, {source}, {}, 0);",
                                u8::from(self.ctx.model.array(shape).two_state)
                            ));
                        }
                        if formal.is_out {
                            fixed_copyouts.push((
                                actual.ok_or("fixed output requires a storage view")?,
                                storage.clone(),
                                self.ctx.model.array(shape).two_state,
                            ));
                        }
                        parameters.push(storage);
                    }
                }
                IrCallArg::NativeRefBound => {
                    // The specialization binds this `ref` formal to record
                    // leaves of its own (SIM-008); its parameters stay null.
                    parameters.push("NULL".to_owned());
                    parameters.extend(formal.native_companions.iter().map(|_| "NULL".to_owned()));
                }
                IrCallArg::NativeValue(value) => {
                    let actual = self.native_value_read(*value)?;
                    if formal.is_out {
                        self.note_ref_store(*value)?;
                    }
                    // A `ref` formal aliases the caller's value and its
                    // companion containers (SIM-008). Its callee publishes
                    // its own stores through that alias.
                    if formal.is_ref() {
                        if !formal.is_const_ref() {
                            self.watch_ref_record(*value)?;
                        }
                        parameters.push(actual);
                        for container in self.ctx.model.native_values[*value].companions.clone() {
                            parameters.push(format!("(void*)&{}", self.container_name(container)?));
                        }
                        if formal.record_marker {
                            parameters.push(self.record_ref_marker(*value)?);
                        }
                        continue;
                    }
                    // A function cannot suspend or be disabled by another
                    // process, and an activation value is private to its
                    // frame: an output or result written in place is then
                    // indistinguishable from copy-out at return, unless the
                    // same value is another operand of this call.
                    if formal.is_out
                        && !function.is_task
                        && self.ctx.model.native_values[*value].activation
                        && args
                            .iter()
                            .filter(
                                |other| matches!(other, IrCallArg::NativeValue(v) if v == value),
                            )
                            .count()
                            == 1
                    {
                        parameters.push(actual);
                        for container in self.ctx.model.native_values[*value].companions.clone() {
                            parameters.push(format!("(void*)&{}", self.container_name(container)?));
                        }
                        continue;
                    }
                    // Otherwise the callee gets a fresh value: inputs and
                    // inouts copy the actual in, outputs and results are
                    // copied back after the callee returns.
                    let callee = formal
                        .native_value
                        .ok_or("native operand requires a native-value formal")?;
                    let storage = self.new_native_value(self.ctx.model.native_values[callee].ty);
                    if matches!(formal.mode, IrFormalMode::Input | IrFormalMode::Inout) {
                        self.line(format!("llg_native_value_copy({storage}, {actual});"));
                    }
                    if formal.is_out {
                        native_copyouts.push((actual, storage.clone()));
                    }
                    parameters.push(storage);
                    // Companion containers follow the same copy-in/copy-out
                    // protocol as container operands (SIM-007).
                    let pairs = formal
                        .native_companions
                        .iter()
                        .copied()
                        .zip(self.ctx.model.native_values[*value].companions.clone())
                        .collect::<Vec<_>>();
                    for (callee, actual) in pairs {
                        let actual = self.container_name(actual)?;
                        let storage = self.new_container(callee)?;
                        let copy =
                            super::containers::copy_function(&self.ctx.model.containers[callee]);
                        if matches!(formal.mode, IrFormalMode::Input | IrFormalMode::Inout) {
                            self.line(format!("{copy}(&{storage}, &{actual});"));
                        }
                        if formal.is_out {
                            container_copyouts.push((copy, actual, storage.clone()));
                        }
                        parameters.push(format!("(void*)&{storage}"));
                    }
                }
                IrCallArg::Container(container) => {
                    let actual = self.container_name(*container)?;
                    // A `ref` formal aliases the caller's storage (SIM-008).
                    if formal.is_ref() {
                        parameters.push(format!("(void*)&{actual}"));
                        continue;
                    }
                    // Otherwise the callee receives fresh storage of its
                    // formal type: inputs copy the actual in, outputs and
                    // results are copied back after the callee returns.
                    let callee = formal
                        .container
                        .ok_or("container operand requires a container formal")?;
                    let storage = self.new_container(callee)?;
                    let copy = super::containers::copy_function(&self.ctx.model.containers[callee]);
                    if matches!(formal.mode, IrFormalMode::Input | IrFormalMode::Inout) {
                        self.line(format!("{copy}(&{storage}, &{actual});"));
                    }
                    if formal.is_out {
                        container_copyouts.push((copy, actual, storage.clone()));
                    }
                    parameters.push(format!("(void*)&{storage}"));
                }
                IrCallArg::ContainerValues { container, values } => {
                    // Element values are evaluated in order into fresh
                    // storage that only this operand references.
                    let storage = self.new_container(*container)?;
                    self.containers.insert(*container, storage.clone());
                    let build = if self.ctx.model.containers[*container].element.is_real() {
                        IrContainerStmt::AssignRealValues {
                            container: *container,
                            values: values.clone(),
                        }
                    } else {
                        IrContainerStmt::AssignValues {
                            container: *container,
                            values: values.clone(),
                        }
                    };
                    self.container_statement(&build)?;
                    parameters.push(format!("(void*)&{storage}"));
                }
                IrCallArg::NativeCall { value, call } => {
                    // The inner result is a fresh temporary that only this
                    // operand references, so the callee may own it directly.
                    let storage = self.new_native_value(self.ctx.model.native_values[*value].ty);
                    self.native_values.insert(*value, storage.clone());
                    self.declare_native_companions(*value)?;
                    self.call_statement(call)?;
                    parameters.push(storage);
                    for container in self.ctx.model.native_values[*value].companions.clone() {
                        parameters.push(format!("(void*)&{}", self.container_name(container)?));
                    }
                }
                IrCallArg::NativeLeaves {
                    ty,
                    leaves,
                    containers,
                } => {
                    let storage = self.new_native_value(*ty);
                    self.native_leaves_into(&storage, *ty, leaves)?;
                    parameters.push(storage);
                    // Container members are fresh copies of their sources.
                    for (callee, source) in
                        formal.native_companions.clone().into_iter().zip(containers)
                    {
                        let copy =
                            super::containers::copy_function(&self.ctx.model.containers[callee]);
                        let source = self.container_name(*source)?;
                        let storage = self.new_container(callee)?;
                        self.line(format!("{copy}(&{storage}, &{source});"));
                        parameters.push(format!("(void*)&{storage}"));
                    }
                }
                IrCallArg::RealArray(array) => {
                    let actual = self.real_array_base(*array)?;
                    if formal.is_ref() {
                        parameters.push(actual);
                        continue;
                    }
                    let shape = formal
                        .real_array
                        .ok_or("real-array operand requires a real-array formal")?;
                    let total = self.ctx.model.array(shape).total;
                    let storage = self.new_real_array(shape);
                    if matches!(formal.mode, IrFormalMode::Input | IrFormalMode::Inout) {
                        self.line(format!(
                            "memcpy({storage}, {actual}, sizeof(double) * {total}ULL);"
                        ));
                    }
                    if formal.is_out {
                        real_copyouts.push((actual, storage.clone(), total));
                    }
                    parameters.push(storage);
                }
                IrCallArg::RealArrayCall { array, call } => {
                    // The inner result is a fresh lexical array that only this
                    // operand references, so the callee may own it directly.
                    let storage = self.new_real_array(*array);
                    self.fixed_arrays.insert(*array, storage.clone());
                    self.call_statement(call)?;
                    parameters.push(storage);
                }
                IrCallArg::RealArrayValues(values) => {
                    let shape = formal
                        .real_array
                        .ok_or("real-array values require a real-array formal")?;
                    let shortreal = self.ctx.model.array(shape).shortreal;
                    let storage = self.new_real_array(shape);
                    for (cell, value) in values.iter().enumerate() {
                        let value = self.expression(value)?;
                        self.line(format!(
                            "{storage}[{cell}] = {};",
                            round_shortreal(value.real(), shortreal)
                        ));
                        self.discard(value);
                    }
                    parameters.push(storage);
                }
                IrCallArg::FixedArray(array) => {
                    let actual = self.fixed_array_address(*array)?;
                    if formal.is_ref() {
                        parameters.push(actual);
                    } else {
                        let storage = self.new_fixed_array(
                            formal
                                .fixed_array
                                .ok_or("descriptor operand requires descriptor formal")?,
                        )?;
                        if matches!(formal.mode, IrFormalMode::Input | IrFormalMode::Inout) {
                            self.line(format!(
                                "llg_fixed_array_copy({storage}, {actual}, {}, 0);",
                                u8::from(formal.two_state)
                            ));
                        }
                        if formal.is_out {
                            fixed_copyouts.push((
                                actual,
                                storage.clone(),
                                self.ctx.model.array(*array).two_state,
                            ));
                        }
                        parameters.push(storage);
                    }
                }

                IrCallArg::Val(expr)
                    if function.rand_feed.is_some() && index == crate::sim::ir::RAND_FEED_SITE =>
                {
                    // A feed's site index is a constant `uint32_t`
                    // (`model::functions::frame_param_fields`).
                    let site = match expr.kind() {
                        IrExprKind::Const(value) if value.bits.len() == 1 => value.bits[0],
                        _ => {
                            return Err(
                                "a randomize feed call needs a constant site index".to_owned()
                            )
                        }
                    };
                    parameters.push(format!("{site}u"));
                }
                IrCallArg::Val(expr) => {
                    let value = self.expression(expr)?;
                    let value = self.convert(
                        value,
                        if formal.real { 0 } else { formal.width },
                        formal.signed,
                        formal.two_state,
                        formal.shortreal,
                    );
                    self.bindings.insert(
                        &crate::sim::ir::call_argument_name(index),
                        Binding {
                            address: format!("&({})", value.code),
                            width: value.width,
                            signed: value.signed,
                            two_state: formal.two_state,
                            shortreal: formal.shortreal,
                            automatic: true,
                        },
                    );
                    parameters.push(if by_value_inputs || value.width == 0 {
                        value.code.clone()
                    } else {
                        format!("&{}", value.code)
                    });
                    owners.push(value);
                }
                IrCallArg::StringVal(expression) => {
                    let value = self.string(expression)?;
                    parameters.push(value.code());
                    native_owners.push(value);
                }
                IrCallArg::ChandleVal(expression) => parameters.push(self.chandle(expression)?),
                IrCallArg::EventVal(event) => {
                    // Pass the object the handle names now, not the handle's
                    // storage, so rebinding the actual cannot move the callee.
                    let address = self.event_address(event)?;
                    let pointer = self.scalar("llg_event_t*", address);
                    parameters.push(format!(
                        "(llg_event_t){{ {pointer} ? {pointer}->object : NULL }}"
                    ));
                }
                IrCallArg::EventAddr(event) => {
                    let address = self.event_address(event)?;
                    if formal.event_marker {
                        parameters.push(address);
                        parameters.push(self.event_marker(event));
                    } else {
                        // An output or inout formal assigns the handle back
                        // when the callee returns. A `ref` formal it forwards
                        // to publishes at that copy-out, as the rebinding of
                        // its object (SV 13.5.2), not when its own call
                        // returns.
                        if let Some(marker) =
                            self.event_formal_marker(event).filter(|_| !formal.is_ref())
                        {
                            let previous = self.scalar("void*", format!("({address})->object"));
                            event_formal_publishes.push((address.clone(), marker, previous));
                        }
                        parameters.push(address);
                    }
                }
                IrCallArg::EventSlot(address) if !formal.is_ref() => {
                    // A value call has no statement after it: the operand
                    // holds the copy the callee writes, stored back like a
                    // statement call's (`event_copyouts`).
                    let slot = self.native_address(address, NativeKind::Chandle)?.address;
                    let copy = self.scalar(
                        "llg_event_t",
                        format!("(llg_event_t){{ *(void**)({slot}) }}"),
                    );
                    event_copyouts.push((address.clone(), copy.clone()));
                    parameters.push(format!("&{copy}"));
                }
                IrCallArg::EventSlot(address) => {
                    let slot = self.native_address(address, NativeKind::Chandle)?.address;
                    // `llg_event_assign` cannot reach the object's marker.
                    // The marker parameter, when the model has one, publishes
                    // at the rebinding, and an output formal it forwards to
                    // at that formal's copy-out. The compare at the return
                    // covers models without it; in others the second toggle
                    // only rechecks a wait.
                    if let Some(publish) = self.handle_store_publish(address, &slot)? {
                        property_publishes.push(publish);
                    }
                    parameters.push(format!("(llg_event_t*){slot}"));
                    if formal.event_marker {
                        parameters.push(self.handle_ref_marker(address, &slot)?);
                    }
                }
                IrCallArg::StringRefAddr {
                    addr: address,
                    observed: true,
                    ..
                } => {
                    // A class string property gets its change marker before
                    // the callee arms a wait on the string it addresses.
                    if let Some(name) = address.strip_prefix('&') {
                        self.observe_class_string_property(name)?;
                    }
                    parameters.push(self.native_address(address, NativeKind::String)?.address);
                }
                IrCallArg::StringOutAddr(address)
                | IrCallArg::StringRefAddr { addr: address, .. } => {
                    parameters.push(self.native_address(address, NativeKind::String)?.address);
                }
                IrCallArg::ElementRef(reference) => {
                    let reference =
                        self.element_reference_binding(reference, formal.record_marker)?;
                    parameters.extend(reference);
                }
                IrCallArg::ChandleRefAddr(address) if self.is_process_slot(address) => {
                    // A `ref` process formal aliases counted process storage;
                    // a module object's readers learn of a rebinding after the
                    // call (only the pointer value is compared).
                    let slot = self.native_address(address, NativeKind::Process)?.address;
                    if let Some(object) = self.ctx.model.objects.iter().find(|object| {
                        object.ty == crate::sim::ir::IrObjectType::Process
                            && slot == format!("&{}", object.c_name)
                    }) {
                        let name = object.c_name.clone();
                        let previous = self.scalar("void*", format!("(void*){name}"));
                        handle_publishes.push((name, previous));
                    }
                    let marker = self.handle_ref_marker(address, &slot)?;
                    parameters.push(format!("(void**){slot}"));
                    parameters.push(marker);
                }
                IrCallArg::ChandleRefAddr(address) => {
                    // The callee publishes its stores through the formal
                    // itself, at the store (SV 13.5.2).
                    let ir_address = address;
                    let address = self.native_address(address, NativeKind::Chandle)?.address;
                    let marker = self.handle_ref_marker(ir_address, &address)?;
                    parameters.push(address);
                    parameters.push(marker);
                }
                IrCallArg::ChandleAddr(address) => {
                    let ir_address = address;
                    let address = self.native_address(address, NativeKind::Chandle)?.address;
                    if let Some(object) = self.ctx.model.objects.iter().find(|object| {
                        object.ty == crate::sim::ir::IrObjectType::Chandle
                            && address == format!("&{}", object.c_name)
                    }) {
                        let name = object.c_name.clone();
                        let previous = self.scalar("void*", name.clone());
                        handle_publishes.push((name, previous));
                    } else if let Some(publish) = self.handle_store_publish(ir_address, &address)? {
                        // A handle property bound to an output formal:
                        // the callee stores in place.
                        property_publishes.push(publish);
                    }
                    parameters.push(address);
                }
                IrCallArg::StringOutTemp {
                    name,
                    init,
                    writeback,
                    storage_addr,
                    ..
                } => {
                    let temporary = self.native_local(name, NativeKind::String);
                    if let Some(init) = init {
                        self.string_assign(&temporary.address, init)?;
                    }
                    let target = self.native_address(writeback, NativeKind::String)?;
                    let storage = if let Some(address) = storage_addr {
                        let storage = self.native_address(address, NativeKind::String)?;
                        self.line(format!(
                            "llg_string_assign({}, {});",
                            storage.address, temporary.address
                        ));
                        storage
                    } else {
                        temporary
                    };
                    parameters.push(storage.address.clone());
                    string_copyouts.push((target, storage));
                }
                IrCallArg::OutAddr(addr) => {
                    let binding = self.address(addr)?;
                    if binding.width != if formal.real { 0 } else { formal.width } {
                        return Err("output argument storage width mismatch".to_owned());
                    }
                    parameters.push(binding.address);
                }
                IrCallArg::OutTemp {
                    name,
                    init,
                    writeback,
                    storage_addr,
                    selector_inits,
                    ..
                } => {
                    for (name, width, signed, two_state, initial) in selector_inits {
                        self.local(name, *width, *signed, *two_state, Some(initial), None)?;
                    }
                    let default = formal.fixed_default.as_ref().map(|value| {
                        IrExpr::new(
                            IrExprKind::Const(value.clone()),
                            value.width,
                            value.signed,
                            None,
                        )
                    });
                    self.local(
                        name,
                        if formal.real { 0 } else { formal.width },
                        formal.signed,
                        formal.two_state,
                        init.as_deref().or(default.as_ref()),
                        None,
                    )?;
                    let temporary = self
                        .lookup(name)
                        .ok_or_else(|| "missing call temporary".to_owned())?;
                    let storage = if let Some(address) = storage_addr {
                        let storage = self.address(address)?;
                        // Only inout has a copy-in value. A static output
                        // keeps its persistent formal until the callee writes it;
                        // a fresh caller temporary is not an output initializer.
                        if init.is_some() {
                            let initial = self.read_binding(&temporary);
                            let initial = self.convert(
                                initial,
                                storage.width,
                                storage.signed,
                                storage.two_state,
                                storage.shortreal,
                            );
                            if storage.width == 0 {
                                self.line(format!("*({}) = {};", storage.address, initial.code));
                            } else {
                                self.line(format!(
                                    "sv4_move({}, &{});",
                                    storage.address, initial.code
                                ));
                            }
                            self.discard(initial);
                        }
                        storage
                    } else {
                        temporary
                    };
                    parameters.push(storage.address.clone());
                    copyouts.push((self.copy_out_target(writeback)?, storage));
                }
                IrCallArg::RefAddr {
                    lhs,
                    read,
                    width,
                    signed,
                    two_state,
                    stop_unselected,
                    ..
                } => {
                    if formal.real {
                        let pointer =
                            self.real_reference_argument(lhs, stop_unselected.as_ref())?;
                        parameters.push(pointer);
                        continue;
                    }
                    let pointer =
                        self.reference_argument(lhs, read, *width, *signed, *two_state)?;
                    if let Some(stop) = stop_unselected {
                        self.unselected_stop(
                            &format!("!llg_ref_selected({pointer})"),
                            stop,
                            stop.waited,
                        );
                    }
                    parameters.push(pointer);
                }
            }
        }
        if let Some(frame) = &function.caller_frame {
            // The caller storage a feed lowered in this scope borrows.
            parameters.extend(self.caller_frame_arguments(frame)?);
        }
        parameters.push(depth.code().to_owned());
        if let Some(site) = dpi_site {
            // The import thunk takes its caller position from here at entry
            // (svGetCallerInfo, SV Annex H.9.3); every argument has already
            // been evaluated, so no other import call intervenes.
            self.line(format!("llg_dpi_next_site = &llg_dpi_sites[{site}];"));
        }
        if function.dpi.is_none() && super::model::vpi_frame_name(self.ctx, function).is_some() {
            // VPI frames (37.39): the callee's frame entry takes the call
            // object that activates it from here, as its vpiOrigin. Every
            // argument has been evaluated, so no other call intervenes;
            // 0 names no object (a call the source does not write). A DPI
            // import has no frame: an export it calls takes no origin.
            let origin = vpi_call
                .and_then(|node| self.ctx.model.vpi_call_rows.get(&node))
                .map_or(0, |row| u64::from(*row) + 1);
            self.line(format!("llg_vpi_next_origin = {origin}u;"));
        }
        let call_mark = self.cancellation_mark();
        let dynamic_target = virtual_dispatch || virtual_call.is_some();
        let result = if coroutine {
            self.coroutine_call(f, function, &parameters)?;
            None
        } else if dispatch_coroutine {
            self.dispatch_coroutine_call(f, function, virtual_call, &parameters)?;
            None
        } else if recursive {
            self.recursive_call(function, recursive_target, parameters, native_result)?
        } else {
            if lean_feed {
                // Its run of temporaries goes before the recursion depth.
                let temps = self.lend_feed_temps(super::super::model::rand_feed_temps(function));
                let depth = parameters.len() - 1;
                parameters.insert(depth, temps);
            }
            let invocation = format!("{callee}({})", parameters.join(", "));
            let result = if let Some(value) = native_result {
                self.line(format!("{} = {invocation};", value.code()));
                Some(CallValue::Native(value))
            } else if super::super::model::owned_packed_result(function) {
                // The callee replaces this initialized slot through its
                // trailing `_llg_result` destination parameter.
                let ty = function.ret.expect("packed result has a type");
                let mut value = self.reserve(ty.width(), ty.signed());
                parameters.push(format!("&{}", value.code));
                self.line(format!("{callee}({});", parameters.join(", ")));
                // A subprogram rendered here (`owned::model`) copies its
                // return variable, a local or static cell of the return
                // type, into the destination, and its depth guard puts the
                // type's X or 0: the result keeps that shape, and a
                // two-state type's value has no X or Z, as every store into
                // the variable converts and its default is 0. An import's
                // thunk or a dispatched override is not covered.
                if function.dpi.is_none() && !dynamic_target {
                    value.shaped = true;
                    value.two_state = ty.two_state();
                }
                Some(CallValue::Numeric(value))
            } else if let Some(ty) = function.ret {
                Some(CallValue::Numeric(self.value(
                    invocation,
                    ty.width(),
                    ty.signed(),
                )))
            } else {
                self.line(format!("{invocation};"));
                None
            };
            result
        };
        // A coroutine call is a resume point, recorded by `line`. A plain
        // callee, or any override behind dynamic dispatch, may disable an
        // activation of this process; copy-out must then be skipped.
        let dynamic = virtual_dispatch || virtual_call.is_some();
        // A coroutine call propagates an exit itself; a plain call, or a
        // dispatched implementation that ran as one, returns.
        if !coroutine {
            self.exit_after_call(f, dynamic);
        }
        if !coroutine && !dispatch_coroutine && (dynamic || self.callee_may_disable(f)) {
            self.cancellation_point();
        }
        self.cancellation_check_covering(call_mark)?;
        for value in owners {
            self.discard(value);
        }
        for (target, storage) in copyouts {
            let mark = self.cancellation_mark();
            let value = self.read_binding(&storage);
            self.copy_out(target, value)?;
            self.cancellation_check_since(mark)?;
        }
        for (target, storage, two_state) in fixed_copyouts {
            self.line(format!(
                "llg_fixed_array_copy({target}, {storage}, {}, 0);",
                u8::from(two_state)
            ));
        }
        for (target, storage, count) in real_copyouts {
            self.publish_real_cells(&target, &storage, count);
        }
        for (copy, target, storage) in container_copyouts {
            self.line(format!("{copy}(&{target}, &{storage});"));
        }
        for (target, storage) in native_copyouts {
            self.line(format!("llg_native_value_copy({target}, {storage});"));
        }
        for (name, previous) in handle_publishes {
            self.line(format!(
                "if ((void*){name} != {previous}) llg_handle_changed(&{name}_llg_dep, (void* const*)&{name}, {previous});"
            ));
        }
        for publish in property_publishes {
            self.finish_handle_store_publish(Some(publish));
        }
        for (address, marker, previous) in event_formal_publishes {
            self.line(format!(
                "if (({address})->object != {previous}) llg_handle_changed({marker}, (void* const*)&({address})->object, {previous});"
            ));
        }
        for (address, copy) in event_copyouts {
            let slot = self.native_address(&address, NativeKind::Chandle)?.address;
            let publish = self.handle_store_publish(&address, &slot)?;
            self.line(format!("*(void**)({slot}) = {copy}.object;"));
            self.finish_handle_store_publish(publish);
        }
        for (target, storage) in string_copyouts {
            self.line(format!(
                "llg_string_assign({}, {});",
                target.address, storage.address
            ));
        }
        self.publish_touches(touches);
        for value in native_owners {
            self.native_discard(value);
        }
        self.native_bindings.pop();
        self.bindings.pop();
        if let Some(region) = region {
            self.close_region(region);
        }
        Ok(result)
    }

    /// Acquire the retained reference of one element in a value scope, which
    /// ends with the call even when the callee is cancelled, and return the
    /// formal's parameters: its address and, for a handle, its marker.
    /// The marker parameter of the record formal holding native value
    /// `value`, forwarded to a formal that takes one.
    fn record_ref_marker(&self, value: usize) -> Result<String, String> {
        self.formal_function()
            .and_then(|function| {
                function
                    .formals
                    .iter()
                    .position(|formal| formal.record_marker && formal.native_value == Some(value))
            })
            .map(super::super::model::handle_marker_param)
            .ok_or_else(|| "a waited record `ref` actual has no change marker".to_owned())
    }

    /// The run stops here, before the callee binds the default of an actual
    /// that no index selected: the report names the call, the scope it ends
    /// is released by the exit path, and the callee never starts.
    /// With index checks off the call binds the default instead.
    pub(super) fn unselected_stop(
        &mut self,
        condition: &str,
        stop: &crate::sim::ir::IrRefStop,
        waited: bool,
    ) {
        let message = if waited {
            crate::sim::ir::UNSELECTED_REF_MESSAGE
        } else {
            crate::sim::ir::UNSELECTED_REF_BIND_MESSAGE
        };
        self.line(format!("if (({condition}) && llg_rt_index_checks()) {{"));
        self.line("llg_rt_mark_failed();");
        // A simulator-generated failure (SIM-009): no `%m` scope, the
        // site frames the scope and the location, and the runtime moves the
        // index-check advice into the hint field.
        self.line(format!(
            "llg_rt_fatal_typed(0, {}, NULL, 0, \"\", {});",
            super::c_string_literal(&crate::sim::ir::with_index_check_hint(message)),
            super::c_string_literal(&format!("{}\u{1f}{}", stop.scope, stop.location)),
        ));
        self.exit_after_call(0, true);
        self.line("}");
    }

    /// `watched`: the callee follows the record through its marker.
    fn element_reference_binding(
        &mut self,
        reference: &crate::sim::ir::IrElementRef,
        watched: bool,
    ) -> Result<Vec<String>, String> {
        let mut acquire = match &reference.root {
            IrElementRoot::Leaves { index, leaves } => {
                let stop = reference
                    .stop_unselected
                    .as_ref()
                    .filter(|_| reference.kind != IrElementRefKind::Record);
                return self.leaf_choice_binding(index, leaves, reference.kind, stop);
            }
            IrElementRoot::Value(value) => {
                self.watch_ref_record(*value)?;
                let address = self.native_value_read(*value)?;
                self.scalar("void*", format!("llg_native_ref_root({address})"))
            }
            IrElementRoot::Element {
                container,
                index,
                key,
            } => self.element_reference_root(*container, index.as_ref(), key.as_ref())?,
        };
        // The run-time positions, which also choose root companions.
        let mut positions = Vec::new();
        for step in &reference.steps {
            let position = match step {
                IrElementStep::Item(position) => position.to_string(),
                IrElementStep::Position(position) => {
                    let position = self.expression(position)?;
                    let code = self.scalar(
                        "int64_t",
                        format!("llg_native_ref_position({})", position.code),
                    );
                    self.discard(position);
                    positions.push(code.clone());
                    code
                }
            };
            acquire = self.scalar(
                "void*",
                format!("llg_native_ref_item({acquire}, {position})"),
            );
        }
        if !reference.steps.is_empty() {
            acquire = self.scalar("void*", format!("llg_native_ref_bind({acquire})"));
        }
        if reference.observed {
            let IrElementRoot::Value(value) = &reference.root else {
                return Err("an observed element reference must bind a native value".to_owned());
            };
            let marker = self
                .record_marker(*value, true)?
                .ok_or("an observed element reference names a record without a marker")?;
            self.line(format!("llg_native_ref_observe({acquire}, {marker});"));
        }
        let scope = self.scalar(
            "llg_value_scope_t*",
            "llg_value_scope_begin_object(sizeof(void*), llg_native_ref_scope_release)".to_owned(),
        );
        self.line(format!(
            "*(void**)llg_value_scope_object({scope}) = {acquire};"
        ));
        // With index checks on, an unselected index stops the run; the scope
        // above releases the reference. A record reads whether the callee
        // waits from its change marker. The bound reference is unselected
        // when its element or any position below it selects nothing.
        if let Some(stop) = reference.stop_unselected.as_ref() {
            let waited = if reference.kind == IrElementRefKind::Record {
                watched
            } else {
                stop.waited
            };
            self.unselected_stop(
                &format!("!llg_native_ref_selected({acquire})"),
                stop,
                waited,
            );
        }
        Ok(match reference.kind {
            IrElementRefKind::String => vec![format!("llg_native_ref_string({acquire})")],
            IrElementRefKind::Handle => vec![
                format!("llg_native_ref_handle({acquire})"),
                format!("llg_native_ref_marker({acquire})"),
            ],
            IrElementRefKind::Real { .. } => vec![format!("llg_native_ref_real({acquire})")],
            IrElementRefKind::Record => {
                let value = format!("llg_native_ref_value({acquire})");
                let mut parameters = vec![value.clone()];
                for companion in &reference.companions {
                    parameters.push(match companion {
                        IrRefCompanion::Mirror { container, items } => {
                            self.companion_mirror(&acquire, &value, *container, items)?
                        }
                        IrRefCompanion::Root {
                            choices,
                            unselected,
                        } => self.root_companion(choices, *unselected, &positions)?,
                    });
                }
                if watched {
                    parameters.push(format!("llg_native_ref_watch({acquire})"));
                }
                parameters
            }
            IrElementRefKind::Packed {
                width,
                signed,
                two_state,
            } => {
                let pointer = self.scoped_reference(
                    "LLG_REF_QUEUE",
                    width,
                    signed,
                    two_state,
                    &format!(".retained = {acquire}, .retained_read = llg_native_ref_packed_read, .retained_write = llg_native_ref_packed_write"),
                );
                vec![pointer]
            }
        })
    }

    /// The companion parameter of a record element's container member: a
    /// call-owned container the runtime keeps equal to the member's nested
    /// slot. Its scope opens after the reference's and the mirror's after
    /// both, so unwinding detaches the mirror before the container goes.
    fn companion_mirror(
        &mut self,
        reference: &str,
        value: &str,
        companion: usize,
        items: &[u32],
    ) -> Result<String, String> {
        let storage = self.new_container(companion)?;
        self.containers.insert(companion, storage.clone());
        let container = &self.ctx.model.containers[companion];
        let kind = match (&container.kind, container.element.is_packed()) {
            (IrContainerKind::Dynamic, true) => "LLG_NATIVE_MIRROR_DYN",
            (IrContainerKind::Queue { .. }, true) => "LLG_NATIVE_MIRROR_QUEUE",
            (IrContainerKind::Dynamic, false) => "LLG_NATIVE_MIRROR_DYN_VALUE",
            (IrContainerKind::Queue { .. }, false) => "LLG_NATIVE_MIRROR_QUEUE_VALUE",
            (IrContainerKind::Associative { .. }, true) => "LLG_NATIVE_MIRROR_ASSOC",
            (IrContainerKind::Associative { .. }, false) => "LLG_NATIVE_MIRROR_ASSOC_VALUE",
        };
        let item = format!("&{}", super::native_values::item_path_untyped(value, items));
        let scope = self.scalar(
            "llg_value_scope_t*",
            "llg_value_scope_begin_object(sizeof(void*), llg_native_ref_mirror_scope_release)"
                .to_owned(),
        );
        self.line(format!(
            "*(void**)llg_value_scope_object({scope}) = llg_native_ref_mirror({reference}, {item}, &{storage}, {kind});"
        ));
        Ok(format!("(void*)&{storage}"))
    }

    /// The companion parameter of a subroutine record's container member:
    /// the record's own companion that the reference's run-time `positions`
    /// select, else the call's empty `unselected` container.
    fn root_companion(
        &mut self,
        choices: &[(Vec<u32>, usize)],
        unselected: Option<usize>,
        positions: &[String],
    ) -> Result<String, String> {
        let mut parameter = match unselected {
            Some(container) => {
                let storage = self.new_container(container)?;
                self.containers.insert(container, storage.clone());
                format!("(void*)&{storage}")
            }
            None => {
                let [(_, container)] = choices else {
                    return Err("a constant root companion has one candidate".to_owned());
                };
                return Ok(format!("(void*)&{}", self.container_name(*container)?));
            }
        };
        for (selected, container) in choices.iter().rev() {
            let test = positions
                .iter()
                .zip(selected)
                .map(|(position, item)| format!("{position} == {item}"))
                .collect::<Vec<_>>()
                .join(" && ");
            parameter = format!(
                "({test}) ? (void*)&{} : {parameter}",
                self.container_name(*container)?
            );
        }
        Ok(self.scalar("void*", parameter))
    }

    /// The formal's parameters for one of the stable leaves a run-time index
    /// selects. Every leaf is rendered first, since a packed one builds a
    /// descriptor; the chain then only picks parameters.
    fn leaf_choice_binding(
        &mut self,
        index: &IrExpr,
        leaves: &[(i32, crate::sim::ir::IrLeafTarget)],
        kind: IrElementRefKind,
        stop: Option<&crate::sim::ir::IrRefStop>,
    ) -> Result<Vec<String>, String> {
        use crate::sim::ir::IrLeafTarget;
        let index = self.expression(index)?;
        let tests = leaves.iter().enumerate().rev().fold(
            "-1".to_owned(),
            |rest, (position, (declared, _))| {
                format!(
                    "llg_native_ref_selects({}, {declared}) ? {position} : {rest}",
                    index.code
                )
            },
        );
        let chosen = self.scalar("int32_t", tests);
        self.discard(index);
        if let Some(stop) = stop {
            self.unselected_stop(&format!("{chosen} < 0"), stop, stop.waited);
        }
        let mut addresses = Vec::with_capacity(leaves.len());
        let mut markers = Vec::new();
        for (_, leaf) in leaves {
            addresses.push(match (leaf, kind) {
                (IrLeafTarget::Address(address), IrElementRefKind::String) => {
                    self.native_address(address, NativeKind::String)?.address
                }
                (IrLeafTarget::Address(address), IrElementRefKind::Handle) => {
                    let slot = self.native_address(address, NativeKind::Chandle)?.address;
                    markers.push(self.handle_ref_marker(address, &slot)?);
                    format!("(void**){slot}")
                }
                (
                    IrLeafTarget::Packed { lhs, read },
                    IrElementRefKind::Packed {
                        width,
                        signed,
                        two_state,
                    },
                ) => self.reference_argument(lhs, read, width, signed, two_state)?,
                (IrLeafTarget::Packed { lhs, .. }, IrElementRefKind::Real { .. }) => {
                    self.real_reference_argument(lhs, None)?
                }
                _ => return Err("selected leaf does not match its reference".to_owned()),
            });
        }
        let pick = |choices: &[String], fallback: String| {
            choices
                .iter()
                .enumerate()
                .rev()
                .fold(fallback, |rest, (position, choice)| {
                    format!("{chosen} == {position} ? {choice} : {rest}")
                })
        };
        Ok(match kind {
            IrElementRefKind::String => vec![self.scalar(
                "llg_string_t*",
                pick(&addresses, "llg_native_ref_detached_string()".to_owned()),
            )],
            IrElementRefKind::Real { .. } => vec![self.scalar(
                "double*",
                pick(&addresses, "llg_native_ref_detached_real()".to_owned()),
            )],
            IrElementRefKind::Handle => {
                let address = pick(&addresses, "llg_native_ref_detached_handle()".to_owned());
                let marker = pick(&markers, "NULL".to_owned());
                vec![
                    self.scalar("void**", address),
                    self.scalar("sv4_t*", marker),
                ]
            }
            IrElementRefKind::Packed {
                width,
                signed,
                two_state,
            } => {
                // No storage: reads see the default and writes are dropped.
                let detached = self.scoped_reference(
                    "LLG_REF_ARRAY",
                    width,
                    signed,
                    two_state,
                    ".index = UINT64_MAX",
                );
                vec![self.scalar("llg_ref_t*", pick(&addresses, detached))]
            }
            IrElementRefKind::Record => {
                return Err("a record has no selected leaf".to_owned());
            }
        })
    }

    /// Acquire the reference of one container element, selected now.
    fn element_reference_root(
        &mut self,
        container: usize,
        index: Option<&IrExpr>,
        key: Option<&crate::sim::ir::IrStringExpr>,
    ) -> Result<String, String> {
        let storage = &self.ctx.model.containers[container];
        let kind = storage.kind.clone();
        let fixed = storage.initial_size.is_some();
        let name = self.container_name(container)?;
        if let Some(key) = key {
            let key = self.string(key)?;
            let code = key.code();
            let acquire = self.scalar(
                "void*",
                format!("llg_assoc_value_ref_acquire_string(&{name}, ({code}).data, ({code}).len)"),
            );
            self.native_discard(key);
            return Ok(acquire);
        }
        let index = index.ok_or("element reference has no selector")?;
        let index = self.expression(index)?;
        let acquire = match kind {
            IrContainerKind::Dynamic => format!(
                "llg_dyn_value_ref_acquire(&{name}, {}, {})",
                index.code,
                u8::from(fixed)
            ),
            IrContainerKind::Queue { .. } => {
                format!("llg_queue_value_ref_acquire(&{name}, {})", index.code)
            }
            IrContainerKind::Associative { .. } => format!(
                "llg_assoc_value_ref_acquire_integral(&{name}, {})",
                index.code
            ),
        };
        let acquire = self.scalar("void*", acquire);
        self.discard(index);
        Ok(acquire)
    }

    #[cfg_attr(not(test), allow(dead_code))] // test-only entry point for owned-call boundary tests
    pub(super) fn native_call(
        &mut self,
        function: usize,
        args: &[IrCallArg],
        depth: IrDepth,
        kind: NativeKind,
    ) -> Result<NativeValue, String> {
        match self.call_values(function, args, depth)? {
            Some(CallValue::Native(value)) if value.kind == kind => Ok(value),
            _ => Err("native call result type mismatch".to_owned()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn native_method_call(
        &mut self,
        function: usize,
        args: &[IrCallArg],
        depth: IrDepth,
        kind: NativeKind,
        receiver: Option<&IrChandleExpr>,
        virtual_dispatch: bool,
        vpi_call: Option<u32>,
    ) -> Result<NativeValue, String> {
        match self.call_target(
            function,
            args,
            depth,
            receiver,
            virtual_dispatch,
            None,
            None,
            vpi_call,
        )? {
            Some(CallValue::Native(value)) if value.kind == kind => Ok(value),
            _ => Err("native method result type mismatch".to_owned()),
        }
    }

    pub(super) fn call_expression(&mut self, call: &IrCallExpr) -> Result<Value, String> {
        Ok(
            match self.call_target(
                call.f,
                &call.args,
                call.depth,
                call.receiver.as_ref(),
                call.virtual_dispatch,
                call.virtual_call.as_ref(),
                call.dpi_site,
                call.vpi_call,
            )? {
                Some(CallValue::Numeric(value)) => value,
                Some(CallValue::Native(_)) => {
                    return Err("native call used as a packed expression".to_owned())
                }
                None if call.void_x => self.value("sv4_x(1, 0)".to_owned(), 1, false),
                None => return Err("void call has no expression value".to_owned()),
            },
        )
    }

    /// When the target of an output/inout copy-out is resolved (decision
    /// S13-D1; 13.5 is silent). A whole addressed storage location (a class
    /// property reached through its handle, or a local or formal) binds at
    /// the call, so a callee that changes the handle does not redirect the
    /// copy-out. Any other target, including a select of such a property, is
    /// resolved when the value is copied out, so its handles and selectors
    /// take their values after the callee returns.
    fn copy_out_target<'l>(&mut self, lhs: &'l IrLhs) -> Result<CopyOutTarget<'l>, String> {
        Ok(match lhs {
            IrLhs::WholeRef { .. } => CopyOutTarget::Bound(self.capture_assignment(lhs)?),
            _ => CopyOutTarget::AtCopyOut(lhs),
        })
    }

    fn resolve_copy_out_target(
        &mut self,
        target: CopyOutTarget<'_>,
    ) -> Result<CapturedAssignment, String> {
        match target {
            CopyOutTarget::Bound(target) => Ok(target),
            CopyOutTarget::AtCopyOut(lhs) => self.capture_assignment(lhs),
        }
    }

    /// Write one copy-out value to its target. A target that is a run of
    /// whole dense array cells is written with one range call.
    fn copy_out(&mut self, target: CopyOutTarget<'_>, value: Value) -> Result<(), String> {
        let value = match &target {
            CopyOutTarget::AtCopyOut(lhs) => match self.dense_stream_store(lhs, value, false)? {
                Some(value) => value,
                None => return Ok(()),
            },
            CopyOutTarget::Bound(_) => value,
        };
        let target = self.resolve_copy_out_target(target)?;
        for (target, piece) in self.prepare_captured_assignment(target, value)? {
            self.store(&target, piece, false, "0")?;
            self.release_target(target);
        }
        Ok(())
    }

    pub(super) fn call_statement(&mut self, call: &IrCall) -> Result<(), String> {
        let function = self.ctx.model.func(call.f);
        // The block owns the call's temporaries and copy-outs; a randomize
        // feed call has neither (its status goes out by address).
        let block =
            function.rand_feed.is_none() || !call.temps.is_empty() || !call.copyouts.is_empty();
        if block {
            self.begin_block(&[]);
        }
        for (name, index, initial) in &call.temps {
            let formal = &function.formals[*index];
            let default = formal.fixed_default.as_ref().map(|value| {
                IrExpr::new(
                    IrExprKind::Const(value.clone()),
                    value.width,
                    value.signed,
                    None,
                )
            });
            self.local(
                name,
                if formal.real { 0 } else { formal.width },
                formal.signed,
                formal.two_state,
                initial.as_ref().or(default.as_ref()),
                None,
            )?;
        }
        let mut targets = Vec::new();
        for (lhs, name, width, signed) in &call.copyouts {
            targets.push((self.copy_out_target(lhs)?, name, *width, *signed));
        }
        if let Some(value) = self.call_target(
            call.f,
            &call.args,
            call.depth,
            call.receiver.as_ref(),
            call.virtual_dispatch,
            call.virtual_call.as_ref(),
            call.dpi_site,
            call.vpi_call,
        )? {
            match value {
                CallValue::Numeric(value) => self.discard(value),
                CallValue::Native(value) => self.native_discard(value),
            }
        }
        for (target, name, width, signed) in targets {
            let mark = self.cancellation_mark();
            let binding = self
                .lookup(name)
                .ok_or_else(|| format!("unknown copyout {name}"))?;
            let value = self.read_binding(&binding);
            let value = self.convert(value, width, signed, false, false);
            self.copy_out(target, value)?;
            self.cancellation_check_since(mark)?;
        }
        if block {
            self.end_block();
        }
        Ok(())
    }
}
