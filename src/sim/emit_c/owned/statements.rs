//! Lexical owners, loop back-edges and explicit nonlocal cleanup.
use super::*;

impl Frame<'_, '_> {
    pub(super) fn begin_block(&mut self, body: &[IrStmt]) {
        self.line("{");
        let position = self.regions.depth();
        let region = self.open_region("mark");
        self.block_regions.push((position, region));
        self.mark_blocks.push(self.layout.current_block());
        self.bindings.push();
        self.event_bindings.push();
        self.native_bindings.push();
        self.block_cells.push(Vec::new());
        self.temp_roots.push(self.slots.clone());
        self.labels.push(
            body.iter()
                .filter_map(|stmt| match stmt {
                    IrStmt::Label(name) => Some((name.clone(), false)),
                    _ => None,
                })
                .collect(),
        );
    }
    pub(super) fn end_block(&mut self) {
        let first = self.block_regions.len().saturating_sub(1);
        self.vpi_block_end(first, true);
        self.vpi_frame_end(first);
        if self.vpi_auto_depth == Some(self.block_regions.len()) {
            self.vpi_auto_depth = None;
        }
        let (_, region) = self.block_regions.pop().expect("matched lexical scope");
        self.mark_blocks.pop();
        self.close_region(region);
        self.bindings.pop();
        self.event_bindings.pop();
        self.native_bindings.pop();
        for cell in self.block_cells.pop().unwrap_or_default() {
            self.release_pooled(cell);
        }
        self.labels.pop();
        self.temp_roots.pop();
        self.line("}");
    }
    pub(super) fn block(&mut self, body: &[IrStmt]) -> Result<(), String> {
        self.begin_block(body);
        self.statements(body)?;
        self.end_block();
        Ok(())
    }
    fn budget(&mut self) {
        let call = crate::sim::emit_c::budget_check(&c_string_literal(
            self.ctx
                .func
                .map(|f| f.diagnostic_name())
                .unwrap_or(self.ctx.model.design_name()),
        ));
        if self.plain_exits() {
            self.exits_to_return = true;
            self.line(format!("if ({call}) goto _llg_return;"));
        } else {
            self.line(format!("if ({call}) return LLG_CO_EXIT;"));
        }
    }
    /// The code of a read-only callback (assertion predicates, sequence and
    /// property callbacks, sampled values) after its declarations. A loop of
    /// a function it inlines leaves at a budget point or when the run stops
    /// through `_llg_return`: the body then becomes a block, so that the jump
    /// skips no initialization in the label's scope, and the label returns
    /// with `fallback` after releasing the frame's scopes.
    pub(super) fn callback_code(&self, fallback: &str) -> String {
        let (prologue, body) = (self.prologue(), self.body());
        if !self.exits_to_return {
            return format!("{prologue}{body}");
        }
        let end = self.resolve_frame_ends(Cow::Owned(format!("    {}\n", regions::FRAME_END)));
        format!("{prologue}    {{\n{body}    }}\n    _llg_return: ;\n{end}    {fallback}")
    }
    pub(super) fn condition(&mut self, expr: &IrExpr) -> Result<String, String> {
        if let Some(result) = self.narrow_condition(expr)? {
            return Ok(result);
        }
        let value = self.word_operand(expr)?;
        let result = self.pooled_scalar(Pooled::I32, value.truth());
        self.discard(value);
        Ok(result)
    }
    pub(super) fn goto(&mut self, label: &str) -> Result<(), String> {
        let target = self
            .labels
            .iter()
            .rposition(|labels| labels.contains_key(label))
            .ok_or_else(|| pending("jumps into another lexical scope"))?;
        if self.labels[target][label] {
            return Err(pending("backward unstructured jumps"));
        }
        self.leave_activations(Some(target));
        let preserved = self.temp_roots[target].clone();
        for slot in 0..self.slots.len() {
            if self.slots[slot] && !preserved.get(slot).copied().unwrap_or(false) {
                // Compile-time liveness remains unchanged for fall-through
                // paths; only this control-flow edge releases these owners.
                self.line(format!("sv4_destroy(&_llg_t[{slot}]);"));
            }
        }
        if target + 1 < self.block_regions.len() {
            self.vpi_block_end(target + 1, false);
            self.vpi_frame_end(target + 1);
        }
        // Every region opened inside the target block: its nested blocks and
        // the calls whose arguments the jump abandons.
        self.exit_regions(self.block_regions[target].0 + 1);
        for block in self.layout.exited_blocks(self.mark_blocks[target]) {
            self.poison_block(block);
        }
        self.line(format!("goto {label};"));
        Ok(())
    }

    fn jump_state(&mut self, state: &IrJumpState) -> Result<(), String> {
        let IrJumpState { name, operation } = state;
        if matches!(operation, IrJumpStateOp::Declare) {
            let variable = self.scalar("uint32_t", "0".to_owned());
            self.jump_states.insert(name.clone(), variable);
            return Ok(());
        }
        let variable = self
            .jump_states
            .get(name)
            .ok_or_else(|| format!("jump state `{name}` is used before its declaration"))?;
        match operation {
            IrJumpStateOp::Declare => {}
            IrJumpStateOp::Set(value) => {
                let line = format!("{variable} = {value}u;");
                self.line(line);
            }
            IrJumpStateOp::GotoIf { first, last, label } => {
                let line = if first == last {
                    format!("if ({variable} == {first}u) {{")
                } else {
                    format!("if ({variable} >= {first}u && {variable} <= {last}u) {{")
                };
                self.line(line);
                self.goto(label)?;
                self.line("}");
            }
        }
        Ok(())
    }

    pub(super) fn statement(&mut self, statement: &IrStmt) -> Result<(), String> {
        self.check_stack()?;
        let touches = self.pending_touches.len();
        let pooled = self.pools.mark();
        self.statement_depth += 1;
        let rendered = self.statement_body(statement);
        self.statement_depth -= 1;
        if rendered.is_ok() {
            self.publish_touches(touches);
        }
        self.pools.release_since(pooled);
        rendered
    }

    /// Publish stores noted since `mark`, once each: element members written
    /// in place and leaves of `ref` record formals. A statement does this as
    /// it ends; a store inside an expression does so at once, because the
    /// statement holding it may suspend or loop before it ends.
    pub(super) fn publish_touches(&mut self, mark: usize) {
        let pending = self.pending_touches.split_off(mark);
        let mut seen = Vec::new();
        for touch in pending {
            if !seen.contains(&touch) {
                self.line(touch.clone());
                seen.push(touch);
            }
        }
    }

    fn statement_body(&mut self, statement: &IrStmt) -> Result<(), String> {
        let cancellation_mark = self.cancellation_mark();
        let nested_mark = self.nested_exits.mark();
        match statement {
            IrStmt::Located { origin, statement } => {
                return self
                    .statement(statement)
                    .map_err(|error| crate::sim::located::locate_at_origin(origin, error))
            }
            IrStmt::Block(body) => self.block(body)?,
            IrStmt::If {
                cond,
                then_,
                els,
                check,
            } => {
                if !check.is_none() {
                    self.qualified_if(cond, then_, els.as_deref(), check)?;
                    self.cancellation_check_since(cancellation_mark)?;
                    return Ok(());
                }
                let condition = self.condition(cond)?;
                self.line(format!("if ({condition})"));
                self.release_scalar(&condition);
                self.block(then_)?;
                if let Some(body) = els {
                    self.line("else");
                    self.block(body)?;
                }
            }
            IrStmt::While { cond, body } => {
                self.line("for (;;) {");
                let condition = self.condition(cond)?;
                self.poison_loop_exit(&format!("!{condition}"));
                self.line(format!("if (!{condition}) break;"));
                self.release_scalar(&condition);
                self.budget();
                self.block(body)?;
                self.line("}");
            }
            IrStmt::Forever { body } => {
                self.line("for (;;) {");
                self.budget();
                self.block(body)?;
                self.line("}");
            }
            IrStmt::For {
                init,
                cond,
                incr,
                body,
            } => {
                self.begin_block(init);
                self.statements(init)?;
                self.line("for (;;) {");
                let condition = self.condition(cond)?;
                self.poison_loop_exit(&format!("!{condition}"));
                self.line(format!("if (!{condition}) break;"));
                self.release_scalar(&condition);
                self.budget();
                self.block(body)?;
                self.block(incr)?;
                self.line("}");
                self.end_block();
            }
            IrStmt::Repeat { count, body } => self.repeat_statement(count, body)?,
            IrStmt::Case {
                sel,
                kind,
                items,
                check,
            } => {
                if !check.is_none() {
                    self.qualified_case(sel, *kind, items, check)?;
                    self.cancellation_check_since(cancellation_mark)?;
                    return Ok(());
                }
                self.case_statement(sel, *kind, items)?;
            }
            IrStmt::WaitCond { cond, sens, body } => {
                self.line("for (;;) {");
                let condition = self.condition(cond)?;
                self.poison_loop_exit(&condition);
                self.line(format!("if ({condition}) break;"));
                self.release_scalar(&condition);
                self.wait_any(sens, None, SuspensionOperation::ConditionWait)?;
                self.line("}");
                self.block(body)?;
            }
            IrStmt::WaitOrder {
                events,
                success,
                failure,
            } => self.wait_order(events, success, failure)?,
            IrStmt::WaitEventTriggered { event, body } => {
                let event = self.event_address(event)?;
                let await_mark = self.cancellation_mark();
                self.await_event_arm(
                    SuspensionOperation::EventTriggeredWait,
                    "event wait",
                    format!("llg_arm_event_triggered(self, {event})"),
                )?;
                self.cancellation_check_covering(await_mark)?;
                self.block(body)?;
            }
            IrStmt::ActivationScope { target, exit, body } => {
                self.activation_scope(*target, exit, body)?
            }
            _ => self.operation_statement(statement)?,
        }
        if self.nested_exits.finish(
            self.ctx.model,
            self.ctx.effects,
            statement,
            crate::sim::execution::ExecutionEffect::Terminate,
            nested_mark,
        ) {
            if self.plain_exits() {
                self.exits_to_return = true;
                self.line("if (LLG_CO_UNLIKELY(llg_rt_exiting())) goto _llg_return;");
            } else {
                self.line("LLG_CO_EXIT_CHECK(ch);");
            }
        }
        if straight_line_statement(statement) {
            self.cancellation_check_covering(cancellation_mark)
        } else {
            self.cancellation_check_since(cancellation_mark)
        }
    }

    /// [`Self::statement_body`] for the statements that nest no others. The
    /// levels of nested statements recurse without a frame of this function,
    /// which holds the values of every form (`crate::stack`).
    fn operation_statement(&mut self, statement: &IrStmt) -> Result<(), String> {
        match statement {
            IrStmt::Nop => self.line(";"),
            IrStmt::FixedArrayDeclare(index) => {
                let pointer = if self.ctx.model.array(*index).real {
                    self.new_real_array(*index)
                } else {
                    self.new_fixed_array(*index)?
                };
                self.fixed_arrays.insert(*index, pointer);
                self.vpi_auto_bind(VpiAutoKey::Array(*index));
            }
            IrStmt::FixedArraySharedDeclare(index) => {
                self.shared_fixed_array(*index)?;
                self.vpi_auto_bind(VpiAutoKey::Array(*index));
            }
            IrStmt::InterfaceBind(binding) => self.interface_bind(binding)?,
            IrStmt::NativeValueDeclare(index) => {
                let pointer = self.new_native_value(self.ctx.model.native_values[*index].ty);
                self.native_values.insert(*index, pointer);
                self.declare_native_companions(*index)?;
                self.vpi_auto_bind(VpiAutoKey::NativeValue(*index));
            }
            IrStmt::NativeValueSharedDeclare(index) => {
                self.shared_native_value(*index)?;
                self.vpi_auto_bind(VpiAutoKey::NativeValue(*index));
            }
            IrStmt::NativeValueCopy { dst, src } => {
                let target = self.native_value_address(*dst)?;
                let source = self.native_value_read(*src)?;
                self.line(format!("llg_native_value_copy({target}, {source});"));
                self.copy_native_companions(*dst, *src)?;
            }
            IrStmt::FixedValueAssign { dst, src, nba }
                if !self.ctx.model.array(dst.array).sparse() =>
            {
                // Dense storage takes the cells of a native item one by one,
                // in the left-to-right order both share (SV 7.6).
                let IrFixedValue::ValueItems { root, items, .. } = src.as_ref() else {
                    return Err("dense fixed-array assignment needs a native item source".into());
                };
                let cells = native_values::fixed_item_cell(self.ctx.model, root, items)?;
                let packed = matches!(cells, IrContainerElement::Packed { .. });
                let item = self.value_item_root(root, items, false)?;
                let item = self.scalar("llg_value_t*", item);
                let total = self.ctx.model.array(dst.array).total;
                if !packed {
                    // A record cell takes its items' packed image.
                    let base = self.dense_array_base(dst.array)?;
                    self.store_or_queue(
                        *nba,
                        format!(
                            "llg_dense_cells_assign_items({base}, {total}ULL, {item}, {});",
                            u8::from(*nba)
                        ),
                    );
                    return Ok(());
                }
                let cell = self.cell_address(dst.array, "_llg_n")?;
                let store = if *nba {
                    format!("llg_nba_after({cell}, {item}->value.items[_llg_n].value.packed, 0)")
                } else {
                    format!("llg_ba_from({cell}, &{item}->value.items[_llg_n].value.packed)")
                };
                self.store_or_queue(
                    *nba,
                    format!("for (uint64_t _llg_n = 0; _llg_n < {total}ULL; ++_llg_n) {store};"),
                );
            }
            IrStmt::FixedValueAssign { dst, src, nba } => {
                // Between two whole arrays nothing runs after the source is
                // read, and the copy keeps its own image where it needs one.
                let source = match src.as_ref() {
                    IrFixedValue::Array(view)
                        if view.array != dst.array
                            && self.whole_fixed_view(view)
                            && self.whole_fixed_view(dst) =>
                    {
                        self.fixed_view(view)?
                    }
                    _ => self.fixed_value(src, dst.array, dst.total)?,
                };
                let target = self.fixed_view(dst)?;
                let two_state = self.ctx.model.array(dst.array).two_state;
                self.store_or_queue(
                    *nba,
                    format!(
                        "llg_fixed_array_copy({target}, {source}, {}, {});",
                        u8::from(two_state),
                        u8::from(*nba)
                    ),
                );
            }
            IrStmt::FixedArrayOrder(order) => self.fixed_array_order(order)?,
            IrStmt::RealArrayOrder(order) => self.real_array_order(order)?,
            IrStmt::FixedArrayFill { array, value, nba } => {
                let address = self.fixed_array_address(*array)?;
                let two_state = self.ctx.model.array(*array).two_state;
                let value = self.expression(value)?;
                self.store_or_queue(
                    *nba,
                    format!(
                        "llg_fixed_array_fill({address}, {}, {}, {});",
                        value.code,
                        u8::from(two_state),
                        u8::from(*nba)
                    ),
                );
                self.discard(value);
            }
            IrStmt::FixedArrayCopy {
                dst,
                src,
                nba,
                slice,
            } => {
                let dst_address = self.fixed_array_address(*dst)?;
                let src_address = self.fixed_array_address(*src)?;
                let two_state = self.ctx.model.array(*dst).two_state;
                self.store_or_queue(
                    *nba,
                    format!(
                        "llg_fixed_array_stream_copy({dst_address}, {src_address}, {}, {}, {slice}u);",
                        u8::from(two_state),
                        u8::from(*nba)
                    ),
                );
            }
            IrStmt::Container(operation) => self.container_statement(operation)?,
            IrStmt::StreamAssign {
                source,
                slice,
                direction,
                targets,
                nba,
            } => self.stream_assignment(source, *slice, *direction, targets, *nba)?,
            IrStmt::Object(operation) => self.object_statement(operation)?,
            IrStmt::DeclString { name, init } => {
                let binding = self.native_local(name, super::native::NativeKind::String);
                if let Some(value) = init {
                    self.string_assign(&binding.address, value)?;
                }
                self.vpi_auto_bind(VpiAutoKey::Name(name.clone()));
            }
            IrStmt::SharedString {
                name,
                init,
                observed,
            } => {
                let owner = self.scalar(
                    "llg_frame_t**",
                    "(llg_frame_t**)llg_value_scope_object(llg_value_scope_begin_object(sizeof(llg_frame_t*), llg_owned_frame_drop))"
                        .to_owned(),
                );
                self.line(format!(
                    "*{owner} = llg_frame_new({}ULL);",
                    if *observed { 2 } else { 1 }
                ));
                self.line(format!(
                    "llg_frame_capture_string(*{owner}, 0u, &(llg_string_t){{0}});"
                ));
                let address = self.scalar(
                    "llg_string_t*",
                    format!("llg_frame_string_address(*{owner}, 0u)"),
                );
                if *observed {
                    // The frame owns the marker; the string carries it, so
                    // stores through any alias (a branch or a `ref` formal)
                    // publish the change (SV 9.4.2, 13.5.2).
                    self.line(format!(
                        "{{ sv4_t* _llg_marker = (sv4_t*)llg_frame_capture_object(*{owner}, 1u, sizeof(sv4_t), llg_dependency_marker_destroy); sv4_t _llg_empty = SV4_EMPTY; *_llg_marker = _llg_empty; {address}->dependency = _llg_marker; {address}->notify = llg_dependency_changed; }}"
                    ));
                }
                self.shared_cells
                    .insert(name.clone(), (format!("(*{owner})"), 0));
                self.bind_native(name, address.clone(), super::native::NativeKind::String);
                if let Some(value) = init {
                    self.string_assign(&address, value)?;
                }
                self.vpi_auto_bind(VpiAutoKey::Name(name.clone()));
            }
            IrStmt::DelayedStringAssign { target, rhs, ticks } => {
                let binding = self.native_lookup(target, super::native::NativeKind::String)?;
                if binding.automatic {
                    return Err(pending("delayed writes to automatic string storage"));
                }
                let ticks = self.delay(ticks)?;
                let value = self.string(rhs)?;
                self.queue_update(format!(
                    "llg_string_nba_after({}, {}, {ticks});",
                    binding.address,
                    value.take_string()
                ));
                self.native_discard(value);
            }
            IrStmt::DelayedChandleAssign { target, rhs, ticks }
                if self.ctx.model.objects.iter().any(|object| {
                    object.ty == IrObjectType::Process && object.c_name == *target
                }) =>
            {
                let ticks = self.delay(ticks)?;
                let value = self.chandle(rhs)?;
                let value = self.scalar("llg_process_handle_t*", value);
                self.queue_update(format!(
                    "llg_process_nba_after(&{target}, {value}, {ticks}, &{target}_llg_dep);"
                ));
            }
            IrStmt::DelayedChandleAssign { target, rhs, ticks } => {
                let binding = self.native_lookup(target, super::native::NativeKind::Chandle)?;
                if binding.automatic {
                    return Err(pending("delayed writes to automatic chandle storage"));
                }
                let ticks = self.delay(ticks)?;
                let mut value = self.chandle(rhs)?;
                if self.updates.any() {
                    value = self.scalar("void*", value);
                }
                let marker = chandle_marker(self.ctx.model, target);
                self.queue_update(format!(
                    "llg_chandle_nba_after((void**)({}), {value}, {ticks}, {marker});",
                    binding.address
                ));
            }
            IrStmt::RandomSeed { seed } => {
                let seed = self.expression(seed)?;
                self.line(format!("llg_process_srandom({});", seed.code));
                self.discard(seed);
            }
            IrStmt::Randomize(operation) => self.rand_statement(operation)?,
            IrStmt::Coverage(operation) => self.coverage_statement(operation)?,
            IrStmt::RandomStateSet { state } => {
                let state = self.string(state)?;
                self.line(format!(
                    "(void)llg_process_set_randstate({});",
                    state.take_string()
                ));
                self.native_discard(state);
            }
            IrStmt::VpiCall { site, name, args } => {
                self.vpi_call(*site, name, args, None)?;
            }
            IrStmt::System(command) => {
                let value = self.system_command(command.as_ref())?;
                self.discard(value);
            }
            IrStmt::Stochastic(op) => self.stochastic(op)?,
            IrStmt::PrintTimescale {
                unit_fs,
                precision_fs,
                label,
            } => self.line(format!(
                "printf(\"Time scale of (%s) is {} / {}\\n\", {});",
                super::super::constants::fs_to_timescale_str(*unit_fs),
                super::super::constants::fs_to_timescale_str(*precision_fs),
                c_string_literal(label)
            )),
            IrStmt::SdfAnnotate { annotation } => {
                self.line(format!("llg_sdf_apply(&llg_sdf_annotation_{annotation});"))
            }
            IrStmt::TimeFormat {
                units,
                precision,
                suffix,
                minimum_field_width,
            } => self.time_format(units, precision, suffix, minimum_field_width)?,
            IrStmt::EventCapture { name, source } => {
                // Snapshot object identity, not the address of an alias that
                // may be rebound while the inline task is suspended.
                let address = self.event_address(source)?;
                let pointer = self.scalar("llg_event_t*", address);
                let local = self.declare(
                    "llg_event_t",
                    "event_capture",
                    format!("{{ {pointer} ? {pointer}->object : NULL }}"),
                );
                self.event_bindings.insert(name, format!("&{local}"));
            }
            IrStmt::EventDeclare { name } => {
                let local = self.declare(
                    "llg_event_t",
                    "event_local",
                    "{ llg_event_object_new() }".to_owned(),
                );
                // A declared event need not be used.
                self.line(format!("(void){local};"));
                self.event_bindings.insert(name, format!("&{local}"));
            }
            IrStmt::DeclLocal {
                name,
                width,
                signed,
                init,
                two_state,
            } => {
                self.local(
                    name,
                    *width,
                    *signed,
                    *two_state,
                    init.as_deref(),
                    Some(frame_cells::declaration_id(statement)),
                )?;
                if *two_state && (1..=u64::BITS).contains(width) {
                    self.note_two_state_cell(name);
                }
                self.vpi_auto_bind(VpiAutoKey::Name(name.clone()));
            }
            IrStmt::SharedLocal {
                name,
                width,
                signed,
                init,
                two_state,
            } => {
                self.shared_local(name, *width, *signed, *two_state, init.as_deref())?;
                self.vpi_auto_bind(VpiAutoKey::Name(name.clone()));
            }
            IrStmt::InertialAssign { lhs, rhs, delay } => self.inertial_assign(lhs, rhs, delay)?,
            IrStmt::InertialEnable(enable) => self.inertial_enable(enable)?,
            IrStmt::SetNetDelay { group, delay } => self.set_net_delay(*group, delay)?,
            IrStmt::UdpStep { state, inputs } => self.udp_step(*state, inputs)?,
            IrStmt::ModulePathStamp { set } => {
                self.line(format!("llg_module_path_stamp(&llg_path_set_{set});"))
            }
            IrStmt::TimingCheckStep => self.line("llg_timing_checks_run();"),
            IrStmt::SwitchControl { switch, state } => {
                let state = self.expression(state)?;
                self.line(format!("llg_switch_control({switch}u, {});", state.code));
                self.discard(state);
            }
            IrStmt::Force {
                lhs,
                eval,
                reads,
                dependencies,
                ..
            } => self.force_task(lhs, Some(eval), reads, dependencies)?,
            IrStmt::Release { lhs } => self.force_task(lhs, None, &[], &[])?,
            IrStmt::Memory { .. } => self.memory_task(statement)?,
            IrStmt::MemoryAccess(task) => self.memory_access_task(task)?,
            IrStmt::MonitorSet { .. } => self.monitor_task(statement)?,
            IrStmt::MonitorEnable(enabled) => {
                self.line(format!("llg_monitor_set({});", u8::from(*enabled)))
            }
            IrStmt::FileControl { op, descriptor } => {
                self.file_control(*op, descriptor.as_deref())?
            }
            IrStmt::Assign { lhs, rhs, nba } => {
                // Storing into a two-state target converts the value itself.
                let rhs = match &rhs.kind {
                    IrExprKind::ToTwoState { a } if lhs_two_state(self.ctx.model, lhs) => a,
                    _ => rhs,
                };
                if !self.assign_words(lhs, rhs, *nba)? {
                    // A whole packed target's shape is known before its value:
                    // the conversion to it joins the value's native expression.
                    let shape = match lhs {
                        IrLhs::Whole(index)
                            if self.callback_results.last() != Some(&Some(*index)) =>
                        {
                            let ty = &self.ctx.model.signal(*index).ty;
                            Some((ty.width(), ty.signed(), ty.two_state()))
                        }
                        IrLhs::WholeRef {
                            width,
                            signed,
                            two_state,
                            shortreal: false,
                            ..
                        } => Some((*width, *signed, *two_state)),
                        _ => None,
                    };
                    // A wide tree's exact temporary, discarded after the store.
                    let mut wide_exact = None;
                    let converted = match shape {
                        Some((width, signed, two_state)) => {
                            match self.narrow_assigned(rhs, width, signed, two_state)? {
                                Some(value) => Some(value),
                                None => self.wide_assigned(rhs, width, signed, two_state)?.map(
                                    |(view, exact)| {
                                        wide_exact = Some(exact);
                                        view
                                    },
                                ),
                            }
                        }
                        None => None,
                    };
                    let value = if let Some(value) = converted {
                        value
                    } else if matches!(lhs, IrLhs::Whole(_) | IrLhs::WholeRef { .. })
                        || self.cell_target_reads_only(lhs)
                    {
                        self.operand(rhs)?
                    } else {
                        self.expression(rhs)?
                    };
                    if let Some(value) = self.dense_stream_store(lhs, value, *nba)? {
                        let writes = self.prepare_assignment(lhs, value)?;
                        for (target, value) in writes {
                            self.store(&target, value, *nba, "0")?;
                            self.release_target(target);
                        }
                    }
                    if let Some(exact) = wide_exact {
                        self.discard(exact);
                    }
                }
            }
            IrStmt::DelayedAssign { lhs, rhs, ticks } => {
                // The delay first and the target last, as industry-standard
                // simulators evaluate them (10.4.2 leaves the order open).
                let ticks = self.delay(ticks)?;
                let value = self.expression(rhs)?;
                let writes = self.prepare_assignment(lhs, value)?;
                for (target, value) in writes {
                    self.store(&target, value, true, &ticks)?;
                    self.release_target(target);
                }
            }
            IrStmt::Delay { ticks } => {
                let ticks = self.delay(ticks)?;
                self.await_arm(
                    SuspensionOperation::Delay,
                    format!("llg_arm_time(self, {ticks})"),
                )?;
            }
            IrStmt::WaitAny { sens, refresh } => {
                if *refresh {
                    self.line("llg_wait_refresh_on_resume(self);");
                }
                self.wait_any(sens, None, SuspensionOperation::EventWait)?
            }
            IrStmt::WaitEvents {
                specs,
                refresh,
                gate_at_write,
            } => {
                if *refresh {
                    self.line("llg_wait_refresh_on_resume(self);");
                }
                if *gate_at_write {
                    self.line("llg_wait_gate_at_write(self);");
                }
                self.wait_events(specs)?
            }
            IrStmt::ClockingSample {
                source,
                sample,
                mode,
            } => {
                let real = matches!(self.ctx.model.signal(*sample).ty, IrType::Real { .. });
                let source = self.canonical_signal(*source);
                let sample = if real {
                    format!("&{}", self.ctx.model.signal(*sample).c_name)
                } else {
                    self.canonical_signal(*sample)
                };
                self.line(match (mode, real) {
                    (IrClockingSampleMode::OneStep, false) => {
                        format!("(void)llg_clocking_sample({source}, {sample});")
                    }
                    (IrClockingSampleMode::OneStep, true) => {
                        format!("(void)llg_clocking_sample_real({source}, {sample});")
                    }
                    (IrClockingSampleMode::Observed, false) => {
                        format!("(void)llg_clocking_sample_observed({source}, {sample});")
                    }
                    (IrClockingSampleMode::Observed, true) => {
                        format!("(void)llg_clocking_sample_observed_real({source}, {sample});")
                    }
                    (IrClockingSampleMode::History(ticks), false) => format!(
                        "(void)llg_clocking_sample_history({source}, {sample}, {ticks}ULL);"
                    ),
                    (IrClockingSampleMode::History(ticks), true) => format!(
                        "(void)llg_clocking_sample_history_real({source}, {sample}, {ticks}ULL);"
                    ),
                });
            }
            IrStmt::ClockingEventTrigger { ev } => {
                let event = self.event_address(ev)?;
                self.line(format!("(void)llg_clocking_event_observed({event});"));
            }
            IrStmt::SampledClockTick { clock } => {
                self.line(format!("llg_sampled_clock_tick({clock}ULL);"));
            }
            IrStmt::AssertionClockPulse { signal } => {
                let name = self.ctx.model.signal(*signal).c_name.clone();
                self.line(format!("llg_assertion_clock_pulse(&{name});"));
            }
            IrStmt::ClockingDrive {
                lhs,
                rhs,
                ticks,
                specs,
                cycles,
            } => self.clocking_drive(lhs, rhs, ticks, specs, cycles.as_deref())?,
            IrStmt::ClockingCycleWait { count, specs } => {
                let count = self.expression(count)?;
                if count.width == 0 {
                    return Err("clocking cycle count must be integral".to_owned());
                }
                let sources = self.clocking_source_entries(specs)?;
                let remaining =
                    self.scalar("uint64_t", format!("llg_repeat_count({})", count.code));
                self.discard(count);
                self.line(format!("if ({remaining} == 0) {{"));
                let array =
                    self.arm_array("llg_wait_src_t", "clocking_sources", specs.len(), &sources);
                self.await_arm(
                    SuspensionOperation::ClockingCycle,
                    format!("llg_arm_clocking_cycle(self, {array}, {}, 1)", specs.len()),
                )?;
                self.line("} else {");
                self.line(format!("while ({remaining} != 0) {{"));
                let array =
                    self.arm_array("llg_wait_src_t", "clocking_sources", specs.len(), &sources);
                self.await_arm(
                    SuspensionOperation::ClockingCycle,
                    format!("llg_arm_clocking_cycle(self, {array}, {}, 0)", specs.len()),
                )?;
                self.line(format!("--{remaining};"));
                self.line("}");
                self.line("}");
            }
            IrStmt::NonblockingEventTriggerWhen { ev, specs, repeat } => {
                let target = self.event_address(ev)?;
                let target = self.scalar("llg_event_t*", target);
                let handle = self.declare(
                    "llg_event_t",
                    "event_target",
                    format!("{{ ({target}) ? ({target})->object : NULL }}"),
                );
                let count = self.event_repeat(repeat.as_ref())?;
                let sources = self.event_specs(specs, false)?;
                self.line(format!(
                    "llg_nba_event_when({sources}, {}, &{handle}, {count});",
                    specs.len()
                ));
            }
            IrStmt::NonblockingEventAssignWhen {
                specs,
                repeat,
                action,
                captures,
                bound,
                ..
            } => {
                // An intra-assignment control captures its RHS and destination
                // selectors before evaluating the repeat/delay control.
                let captures =
                    self.prepare_captures(captures.iter().map(|c| (c.storage(), c.initial())))?;
                let count = self.event_repeat(repeat.as_deref())?;
                // Context expressions can exit nonlocally. Keep action values
                // in registered slots until they, too, have finished.
                let sources = self.event_specs(specs, false)?;
                let frame = self.name("event_action");
                let frame = self.publish_captures(&frame, captures);
                self.line(format!(
                    "llg_nba_event_assign_when({sources}, {}, {count}, {action}, {frame}, {});",
                    specs.len(),
                    i32::from(*bound)
                ));
            }
            IrStmt::EventTrigger { ev } => {
                let event = self.event_address(ev)?;
                self.line(format!("llg_event_trigger({event});"));
            }
            IrStmt::NonblockingEventTrigger { ev, ticks } => {
                let event = self.event_address(ev)?;
                match ticks {
                    Some(ticks) => {
                        let delay = self.delay(ticks)?;
                        self.line(format!("llg_nba_event_after({event}, {delay});"));
                    }
                    None => self.line(format!("llg_nba_event({event});")),
                }
            }
            IrStmt::EventAssign { target, source } => {
                let marker = self.event_formal_marker(target);
                let target = self.event_address(target)?;
                let previous = marker
                    .as_ref()
                    .map(|_| self.scalar("void*", format!("({target})->object")));
                if let Some(source) = source {
                    let source = self.event_address(source)?;
                    self.line(format!("llg_event_assign({target}, {source});"));
                } else {
                    self.line(format!("llg_event_assign_null({target});"));
                }
                if let (Some(marker), Some(previous)) = (marker, previous) {
                    self.line(format!(
                        "if (({target})->object != {previous}) llg_handle_changed({marker}, (void* const*)&({target})->object, {previous});"
                    ));
                }
            }
            IrStmt::Fork {
                join_kind,
                branches,
                target,
            } => {
                let kind = match join_kind {
                    IrJoinKind::Join => "LLG_JOIN",
                    IrJoinKind::Any => "LLG_JOIN_ANY",
                    IrJoinKind::None => "LLG_JOIN_NONE",
                    IrJoinKind::Detached | IrJoinKind::Bound => {
                        return Err("a detached process needs a captured frame".to_owned())
                    }
                };
                let group = self.fork_group(kind, *target);
                for (function, label) in branches {
                    self.line(format!(
                        "llg_fork(&{function}_desc, {}, {group});",
                        c_string_literal(label)
                    ));
                }
                if !branches.is_empty() && join_kind.suspends() {
                    self.await_arm(
                        SuspensionOperation::ForkJoin,
                        format!("llg_arm_join(self, {group})"),
                    )?;
                }
            }
            IrStmt::CapturedFork {
                join_kind,
                branches,
                target,
            } => {
                self.captured_fork(*join_kind, branches, *target)?;
            }
            IrStmt::DisableTarget { target } => {
                self.line(format!(
                    "llg_disable_target(self, {}u, {}u);",
                    target.declaration(),
                    target.instance()
                ));
                self.cancellation_point();
            }
            IrStmt::DeferredAssertionDisable {
                target,
                flush_scope,
                assertion,
            } => {
                if let Some(identity) = assertion {
                    self.line(format!("llg_deferred_assertion_cancel({identity}ULL);"));
                }
                if *flush_scope {
                    self.line(format!(
                        "llg_deferred_assertion_flush_scope({}u, {}u);",
                        target.declaration(),
                        target.instance()
                    ));
                }
            }
            IrStmt::QueueProceduralAssertion { index, captures } => {
                if captures.is_empty() {
                    self.line(format!("llg_assertion_queue({index}u);"));
                } else {
                    let frame = self.queued_values(captures)?;
                    self.line(format!("llg_assertion_queue_values({index}u, {frame}); }}"));
                }
            }
            IrStmt::WaitFork => {
                self.await_arm(SuspensionOperation::WaitFork, "llg_arm_wait_fork(self)")?
            }
            IrStmt::DisableFork => self.line("llg_disable_fork(self);"),
            IrStmt::Display {
                fmt, args, newline, ..
            } => {
                let args = args
                    .iter()
                    .map(|(value, real)| {
                        if *real {
                            IrDisplayArg::Real(value.clone())
                        } else {
                            IrDisplayArg::Packed(value.clone())
                        }
                    })
                    .collect::<Vec<_>>();
                self.display(fmt, &args, "", *newline, None, self.ctx.model.precision_fs)?;
            }
            IrStmt::DisplayTyped {
                fmt,
                args,
                scope,
                newline,
                descriptor,
                time_unit_fs,
                ..
            } => self.display(
                fmt,
                args,
                scope,
                *newline,
                descriptor.as_ref(),
                *time_unit_fs,
            )?,
            IrStmt::AssertionControl { kind, args, scopes } => {
                self.assertion_control(*kind, args, scopes)?
            }
            IrStmt::Expect {
                identity,
                fail_action,
                captures,
            } => {
                if !captures.is_empty() {
                    let frame = self.queued_values(captures)?;
                    self.line(format!(
                        "llg_assertion_expect_values({identity}ULL, {frame}); }}"
                    ));
                }
                self.line(format!(
                    "if (!llg_assertion_expect_start({identity}ULL, {})) {{",
                    u8::from(*fail_action)
                ));
                self.leave_activations(None);
                self.line("goto _llg_return; }");
                self.await_arm(
                    SuspensionOperation::Expect,
                    format!("llg_arm_assertion(self, {identity}ULL)"),
                )?;
            }
            IrStmt::DeferredImmediateAssertion { .. } => self.deferred_assertion(statement)?,
            IrStmt::ImmediateAssertion {
                kind,
                condition,
                if_true,
                if_false,
                label,
                location,
                identity,
                control_scope,
            } => {
                let kind_name = match kind {
                    IrImmediateAssertionKind::Assert => "LLG_ASSERTION_ASSERT",
                    IrImmediateAssertionKind::Assume => "LLG_ASSERTION_ASSUME",
                    IrImmediateAssertionKind::Cover => "LLG_ASSERTION_COVER",
                };
                let label = c_string_literal(label);
                let location = c_string_literal(location);
                // Only designs that call a control task query the control
                // state; it gates checking and each action, never counts.
                // The query is repeated per use instead of held in a local,
                // since an action arm may suspend.
                let controls = control_scope.as_ref().map(|scope| {
                    format!(
                        "llg_immediate_assertion_controls({kind_name}, {label}, {})",
                        c_string_literal(scope)
                    )
                });
                // Assertion coverage counts each enabled check (S46-D8).
                let item_index = self
                    .ctx
                    .model
                    .assertion_coverage
                    .as_ref()
                    .and_then(|table| table.item_index(*identity));
                let item = item_index.map(|index| format!("&llg_model_acov_items[{index}]"));
                // VPI assertion control (39.5.2) keeps the controls of an
                // immediate item on the item; only models with a VPI catalog
                // read them.
                let item_control = item_index
                    .filter(|_| self.ctx.model.vpi_catalog)
                    .map(|index| format!("llg_model_acov_items[{index}].control"));
                let guard = |rule: &str, bit: &str| -> Option<String> {
                    let mut terms = Vec::new();
                    if let Some(query) = &controls {
                        terms.push(format!("({query} & {rule})"));
                    }
                    if let Some(control) = &item_control {
                        terms.push(format!("!({control} & {bit})"));
                    }
                    (!terms.is_empty()).then(|| terms.join(" && "))
                };
                let checked = guard("LLG_IMMEDIATE_CHECKED", "LLG_ACOV_CTL_OFF");
                let pass_guard = guard("LLG_IMMEDIATE_PASS_ACTION", "LLG_ACOV_CTL_PASS_OFF");
                let fail_guard = guard("LLG_IMMEDIATE_FAIL_ACTION", "LLG_ACOV_CTL_FAIL_OFF");
                if let Some(checked) = &checked {
                    self.line(format!("if ({checked}) {{"));
                }
                let condition = self.condition(condition)?;
                self.line(format!("if ({condition}) {{"));
                if let Some(item) = &item {
                    self.line(format!("llg_acov_check({item}, 1);"));
                }
                if *kind == IrImmediateAssertionKind::Cover {
                    self.line(format!(
                        "llg_assertion_cover({identity}ULL, {label}, {location});"
                    ));
                }
                if let Some(body) = if_true {
                    if let Some(pass_guard) = &pass_guard {
                        self.line(format!("if ({pass_guard}) {{"));
                    }
                    self.block(body)?;
                    if pass_guard.is_some() {
                        self.line("}");
                    }
                }
                self.line("} else {");
                if let Some(item) = &item {
                    self.line(format!("llg_acov_check({item}, 0);"));
                }
                let default_failure =
                    if_false.is_none() && *kind != IrImmediateAssertionKind::Cover;
                if let Some(fail_guard) = &fail_guard {
                    if if_false.is_some() || default_failure {
                        self.line(format!("if ({fail_guard}) {{"));
                    }
                }
                if let Some(body) = if_false {
                    self.block(body)?;
                } else if default_failure {
                    self.line(format!(
                        "llg_assertion_failure({kind_name}, {identity}ULL, {label}, {location});"
                    ));
                }
                if fail_guard.is_some() && default_failure {
                    // $assertfailoff also stops the default failure report,
                    // but the failure is still counted (SV 20.12).
                    self.line(format!("}} else llg_assertion_failure_quiet({kind_name});"));
                } else if fail_guard.is_some() && if_false.is_some() {
                    self.line("}");
                }
                self.line("}");
                if checked.is_some() {
                    self.line("}");
                }
            }
            IrStmt::Severity {
                level,
                fmt,
                args,
                scope,
                location,
                fatal_finish_number,
                origin,
                skip_finals,
            } => {
                let values = self.formatted_arguments(args, self.ctx.model.precision_fs)?;
                // A simulator-generated failure or warning has no `%m` and
                // is reported under a simulator id: the runtime tells it by
                // the empty scope (the site still names the scope).
                let scope = if origin.is_simulator() {
                    ""
                } else {
                    scope.as_str()
                };
                let (scope, location) = (c_string_literal(scope), c_string_literal(location));
                if *level == IrSeverityLevel::Fatal {
                    let number = fatal_finish_number
                        .ok_or_else(|| "fatal task missing finish number".to_owned())?;
                    if *origin == IrSeverityOrigin::RuntimeFailure {
                        self.line("llg_rt_mark_failed();");
                    }
                    if *skip_finals {
                        self.line("llg_rt_skip_finals();");
                    }
                    self.line(format!(
                        "llg_rt_fatal_typed({number}, {fmt}, {values}, {}, {scope}, {location});",
                        args.len()
                    ));
                } else {
                    if *origin == IrSeverityOrigin::RuntimeFailure {
                        self.line("llg_rt_mark_failed();");
                    }
                    let level = match level {
                        IrSeverityLevel::Info => "LLG_SEVERITY_INFO",
                        IrSeverityLevel::Warning => "LLG_SEVERITY_WARNING",
                        _ => "LLG_SEVERITY_ERROR",
                    };
                    self.line(format!(
                        "llg_rt_severity_typed({level}, {fmt}, {values}, {}, {scope}, {location});",
                        args.len()
                    ));
                }
            }
            IrStmt::PlusArg(expr) => {
                let value = self.expression(expr)?;
                self.discard(value);
            }
            IrStmt::Call(call) => self.call_statement(call)?,
            IrStmt::Return { value } => {
                if let Some(value) = value {
                    let address = self
                        .return_address
                        .clone()
                        .ok_or_else(|| "value return in a void procedure".to_owned())?;
                    let target = self.address(&address)?;
                    let value = self.expression(value)?;
                    let value = self.convert(
                        value,
                        target.width,
                        target.signed,
                        target.two_state,
                        target.shortreal,
                    );
                    // A dumped result publishes: its waveform entry needs the
                    // change mark of an ordinary store.
                    let publish = self.return_publishes && !self.read_only_callback;
                    if target.width == 0 {
                        self.line(if publish {
                            format!("llg_ba_d({}, {});", target.address, value.code)
                        } else {
                            format!("*({}) = {};", target.address, value.code)
                        });
                    } else if publish {
                        self.line(format!("llg_ba_from({}, &{});", target.address, value.code));
                    } else {
                        let store = self.move_into_local(
                            &target.address,
                            target.width,
                            target.signed,
                            &format!("&{}", value.code),
                        );
                        self.line(store);
                    }
                    self.discard(value);
                }
                self.leave_activations(None);
                self.line("goto _llg_return;");
            }
            IrStmt::Label(label) => {
                self.labels
                    .last_mut()
                    .ok_or_else(|| "label outside a lexical block".to_owned())?
                    .insert(label.clone(), true);
                self.line(format!("{label}: ;"));
            }
            IrStmt::Goto(label) => self.goto(label)?,
            IrStmt::JumpState(state) => self.jump_state(state)?,
            IrStmt::WaveFile(_)
            | IrStmt::WaveFileValue(_)
            | IrStmt::WaveDumpVars(_)
            | IrStmt::WaveLimit(_)
            | IrStmt::WaveOn
            | IrStmt::WaveOff
            | IrStmt::WaveDumpAll
            | IrStmt::WaveFlush => {
                if !self.ctx.model.waveform {
                    return Err("wave control without waveform-enabled model".to_owned());
                }
                match statement {
                    IrStmt::WaveFile(path) => self.line(format!(
                        "llg_wave_file({}, llg_time());",
                        c_string_literal(path)
                    )),
                    IrStmt::WaveFileValue(path) => {
                        let path = self.string(path)?;
                        let address = &path.address;
                        self.line(format!(
                            "llg_wave_file_bytes(({address})->data, ({address})->len, llg_time());"
                        ));
                        self.native_discard(path);
                    }
                    IrStmt::WaveDumpVars(selection) => {
                        if selection.names().is_empty() {
                            self.line(format!(
                                "llg_wave_dumpvars_select(llg_time(), {}u, NULL, 0u);",
                                selection.depth()
                            ));
                        } else {
                            let names = selection
                                .names()
                                .iter()
                                .map(|name| c_string_literal(name))
                                .collect::<Vec<_>>()
                                .join(", ");
                            let array = self.declare_array_init(
                                "const char*",
                                "wave_names",
                                selection.names().len(),
                                &names,
                            );
                            self.line(format!(
                                "llg_wave_dumpvars_select(llg_time(), {}u, {array}, {}u);",
                                selection.depth(),
                                selection.names().len()
                            ));
                        }
                    }
                    IrStmt::WaveLimit(expr) => {
                        let value = self.expression(expr)?;
                        self.line(format!(
                            "llg_wave_limit(sv4_to_u64({}), llg_time());",
                            value.code
                        ));
                        self.discard(value);
                    }
                    IrStmt::WaveOn => self.line("llg_wave_on(llg_time());"),
                    IrStmt::WaveOff => self.line("llg_wave_off(llg_time());"),
                    IrStmt::WaveDumpAll => self.line("llg_wave_dumpall(llg_time());"),
                    IrStmt::WaveFlush => self.line("llg_wave_flush(llg_time());"),
                    _ => unreachable!("waveform control classification"),
                }
            }
            IrStmt::WaveIgnored { task, location } => self.line(format!(
                "llg_rt_wave_ignored({}, {});",
                c_string_literal(task),
                c_string_literal(location)
            )),
            IrStmt::Finish => self.line("llg_rt_finish();"),
            IrStmt::FinishControl {
                verbosity,
                location,
            } => self.line(format!(
                "llg_rt_finish_with_level({verbosity}, {});",
                c_string_literal(location)
            )),
            IrStmt::StopControl {
                verbosity,
                location,
            } => {
                let function_stop = self.ctx.func.is_some_and(|function| !function.is_task());
                if self.deferred_action {
                    self.line(format!(
                        "llg_rt_action_stop({verbosity}, {});",
                        c_string_literal(location)
                    ));
                } else if function_stop {
                    self.line(format!(
                        "llg_rt_request_stop({verbosity}, {});",
                        c_string_literal(location)
                    ));
                } else {
                    self.await_arm(
                        SuspensionOperation::Stop,
                        format!(
                            "llg_arm_stop(self, {verbosity}, {})",
                            c_string_literal(location)
                        ),
                    )?;
                }
            }
            IrStmt::ProgramExit => self.line("llg_program_exit(self);"),
            IrStmt::Located { .. }
            | IrStmt::Block(_)
            | IrStmt::If { .. }
            | IrStmt::While { .. }
            | IrStmt::Forever { .. }
            | IrStmt::For { .. }
            | IrStmt::Repeat { .. }
            | IrStmt::Case { .. }
            | IrStmt::WaitCond { .. }
            | IrStmt::WaitOrder { .. }
            | IrStmt::WaitEventTriggered { .. }
            | IrStmt::ActivationScope { .. } => {
                return Err("a nesting statement has no operation of its own".to_owned())
            }
        }
        Ok(())
    }

    fn repeat_statement(&mut self, count: &IrExpr, body: &[IrStmt]) -> Result<(), String> {
        let count = self.expression(count)?;
        if count.width == 0 {
            return Err(pending("real-valued repeat counts"));
        }
        let code = format!("sv4_repeat_count({})", count.code);
        let width = count.width;
        let count = self.replace(count, code, width, false);
        self.line(format!("while ({}) {{", count.truth()));
        self.budget();
        self.block(body)?;
        let one = self.value(
            format!("sv4_from_u64(1, {}, 0)", count.width),
            count.width,
            false,
        );
        self.assign(
            &format!("&{}", count.code),
            &format!("sv4_sub({}, {})", count.code, one.code),
        );
        self.discard(one);
        self.line("}");
        self.discard(count);
        Ok(())
    }

    fn case_statement(
        &mut self,
        sel: &IrExpr,
        kind: IrCaseKind,
        items: &[IrCaseItem],
    ) -> Result<(), String> {
        let selector = self.expression(sel)?;
        if let Some(labels) = case_labels(kind, selector.width, items) {
            return self.case_dispatch(
                selector,
                kind,
                items,
                &labels,
                &IrUniquePriorityCheck::None,
            );
        }
        let matched = self.pooled_scalar(Pooled::I32, "0".to_owned());
        for item in items.iter().filter(|item| !item.exprs.is_empty()) {
            self.line(format!("if (!{matched}) {{"));
            let (hit_id, hit) = self.pooled(Pooled::I32, "0".to_owned());
            for expression in &item.exprs {
                self.line(format!("if (!{hit}) {{"));
                self.case_item_hit(kind, &selector, expression, |hit_now| {
                    format!("{hit} = {hit_now};")
                })?;
                self.line("}");
            }
            self.line(format!("if ({hit}) {{ {matched} = 1;"));
            self.release_pooled(hit_id);
            self.block(&item.body)?;
            self.line("}");
            self.line("}");
        }
        if let Some(default) = items.iter().find(|item| item.exprs.is_empty()) {
            self.line(format!("if (!{matched})"));
            self.block(&default.body)?;
        }
        self.discard(selector);
        Ok(())
    }

    /// A case whose items are all known constants (`case_labels`) dispatches on the
    /// selector's value word through a C `switch` when it is known, else through
    /// compares (none for an exact case of a `shaped` selector on the compact
    /// backend: no item matches a selector with an X or Z bit); the first item an
    /// equal value names wins.
    /// Bodies stay outside any `switch` (it would capture `break` or resume labels)
    /// and are emitted in item order, the order in which `scan_statements` numbers
    /// their suspension sites.
    ///
    /// A `unique` or `unique0` case counts the matching items (12.5.3), so its violation
    /// check sees the count of the general form (`qualified_case`); a `priority` case
    /// stops at the first match.
    pub(super) fn case_dispatch(
        &mut self,
        selector: Value,
        kind: IrCaseKind,
        items: &[IrCaseItem],
        labels: &[(u64, usize, usize)],
        check: &IrUniquePriorityCheck,
    ) -> Result<(), String> {
        let arm = self.pooled_scalar(Pooled::I32, "-1".to_owned());
        let count = (!check.is_none() && !check.is_priority())
            .then(|| self.pooled_scalar(Pooled::I32, "0".to_owned()));
        let leaf = format!(
            "&{}, {}, {}",
            selector.code,
            selector.width,
            u8::from(selector.signed)
        );
        // A selector that is not `shaped` holds its routine's shape, which
        // the test compares with the planned one.
        let unknown = if selector.shaped {
            "LLG_NV_B"
        } else {
            "LLG_NV_TB"
        };
        self.line(format!("if ({unknown}({leaf}) == 0) {{"));
        self.line(format!("switch (LLG_NV_A({leaf})) {{"));
        for (value, item, matches) in labels {
            match &count {
                Some(count) => self.line(format!(
                    "case {value}ULL: {arm} = {item}; {count} = {matches}; break;"
                )),
                None => self.line(format!("case {value}ULL: {arm} = {item}; break;")),
            }
        }
        self.line("default: break;");
        self.line("}");
        // An X or Z bit, or another shape than planned. A known item never
        // case-equals a selector with an X or Z bit (12.5), so an exact case
        // of a `shaped` selector compares none where the forms are.
        if kind != IrCaseKind::Exact || !self.inline_forms() || !selector.shaped {
            self.line("} else {");
            self.case_unknown_selector(&selector, kind, items, &arm, count.as_deref())?;
        }
        self.line("}");
        self.discard(selector);
        let end = self.name("case_end");
        // The first item without values is the default, as in the general
        // form; no arm picks any other.
        let default = items.iter().position(|item| item.exprs.is_empty());
        let matched = count.unwrap_or_else(|| format!("({arm} >= 0)"));
        self.qualifier_diagnostic(check, &matched, default.is_some());
        let targets = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                (!item.exprs.is_empty() || Some(index) == default).then(|| self.name("case_item"))
            })
            .collect::<Vec<_>>();
        self.line(format!("switch ({arm}) {{"));
        for (index, (item, target)) in items.iter().zip(&targets).enumerate() {
            if let Some(target) = target.as_ref().filter(|_| !item.exprs.is_empty()) {
                self.line(format!("case {index}: goto {target};"));
            }
        }
        let otherwise = default
            .and_then(|index| targets[index].as_deref())
            .unwrap_or(&end);
        self.line(format!("default: goto {otherwise};"));
        self.line("}");
        for (item, target) in items.iter().zip(&targets) {
            if let Some(target) = target {
                // A labeled statement of its own: the block after it opens
                // like every other block of the frame layout.
                self.line(format!("{target}: ;"));
                self.block(&item.body)?;
                self.line(format!("goto {end};"));
            }
        }
        self.line(format!("{end}: ;"));
        Ok(())
    }

    /// The compares of `case_dispatch` for a selector with an X or Z bit:
    /// each item value in order sets `arm` to the first item that matches,
    /// and with a `count` each matching item counts once.
    fn case_unknown_selector(
        &mut self,
        selector: &Value,
        kind: IrCaseKind,
        items: &[IrCaseItem],
        arm: &str,
        count: Option<&str>,
    ) -> Result<(), String> {
        for (index, item) in items.iter().enumerate() {
            let Some(count) = count else {
                for expression in &item.exprs {
                    self.line(format!("if ({arm} < 0) {{"));
                    self.case_item_hit(kind, selector, expression, |hit| {
                        format!("if ({hit}) {arm} = {index};")
                    })?;
                    self.line("}");
                }
                continue;
            };
            if item.exprs.is_empty() {
                continue;
            }
            // One candidate per item, however many of its values match.
            let (hit_id, hit) = self.pooled(Pooled::I32, "0".to_owned());
            for expression in &item.exprs {
                self.line(format!("if (!{hit}) {{"));
                self.case_item_hit(kind, selector, expression, |hit_now| {
                    format!("{hit} = {hit_now};")
                })?;
                self.line("}");
            }
            self.line(format!(
                "if ({hit}) {{ ++{count}; if ({arm} < 0) {arm} = {index}; }}"
            ));
            self.release_pooled(hit_id);
        }
        Ok(())
    }

    /// Emit `consume`'s statement on the C condition that the case item
    /// `expression` matches `selector` by `kind`: an in-line compare of both
    /// planes where the item is a constant of a narrow selector's width
    /// (`Frame::case_item_form`), else the routine's result, which lives
    /// until the statement has read it.
    pub(super) fn case_item_hit(
        &mut self,
        kind: IrCaseKind,
        selector: &Value,
        expression: &IrExpr,
        consume: impl FnOnce(&str) -> String,
    ) -> Result<(), String> {
        if let Some(form) = self.case_item_form(kind, selector, expression) {
            self.line(consume(&form));
            return Ok(());
        }
        let value = self.expression(expression)?;
        let result = if kind == IrCaseKind::Inside {
            value
        } else if selector.width == 0 || value.width == 0 {
            let hit = format!("({} == {})", selector.real(), value.real());
            self.line(consume(&hit));
            self.discard(value);
            return Ok(());
        } else {
            let code = format!("{}({}, {})", kind.cmp_fn(), selector.code, value.code);
            self.replace(value, code, 1, false)
        };
        self.line(consume(&result.truth()));
        self.discard(result);
        Ok(())
    }

    fn wait_order(
        &mut self,
        events: &[IrEventRef],
        success: &[IrStmt],
        failure: &[IrStmt],
    ) -> Result<(), String> {
        if events.is_empty() {
            return Err("wait_order requires at least one event".to_owned());
        }
        let mut addresses = Vec::new();
        for event in events {
            addresses.push(self.event_address(event)?);
        }
        let list = if addresses.is_empty() {
            "NULL".to_owned()
        } else {
            self.arm_array(
                "const llg_event_t*",
                "ordered_events",
                addresses.len(),
                &addresses.join(", "),
            )
        };
        let success_flag = self.scalar("int32_t", "0".to_owned());
        let await_mark = self.cancellation_mark();
        self.await_event_arm(
            SuspensionOperation::WaitOrder,
            "wait_order",
            format!(
                "llg_arm_order(self, {list}, {}, &{success_flag})",
                events.len()
            ),
        )?;
        self.cancellation_check_covering(await_mark)?;
        self.line(format!("if ({success_flag} > 0)"));
        self.block(success)?;
        self.line(format!("else if ({success_flag} < 0)"));
        self.block(failure)?;
        Ok(())
    }
}

/// The switch labels of a case (`Frame::case_dispatch`): each item value
/// with the first item that names it and the number of items that name it,
/// when the case compares packed values (`case`, `casez`, `casex`) of 1 to
/// 64 bits and every item value is a constant of the selector's width
/// without X or Z bits. Such a value equals a known selector exactly where
/// the case's compare matches it: wildcard bits come only from X and Z bits.
pub(super) fn case_labels(
    kind: IrCaseKind,
    width: u32,
    items: &[IrCaseItem],
) -> Option<Vec<(u64, usize, usize)>> {
    if !matches!(
        kind,
        IrCaseKind::Exact | IrCaseKind::Casez | IrCaseKind::Casex
    ) || !(1..=u64::BITS).contains(&width)
    {
        return None;
    }
    let mut labels: Vec<(u64, usize, usize)> = Vec::new();
    // Each value's label and the last item that counted it: an item naming
    // a value twice is one match.
    let mut seen = std::collections::HashMap::new();
    for (index, item) in items.iter().enumerate() {
        for expression in &item.exprs {
            let IrExprKind::Const(constant) = &expression.kind else {
                return None;
            };
            if constant.width != width {
                return None;
            }
            let value = super::narrow::known_constant(constant)?;
            match seen.entry(value) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert((labels.len(), index));
                    labels.push((value, index, 1));
                }
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    let (label, last) = entry.get_mut();
                    if *last != index {
                        *last = index;
                        labels[*label].2 += 1;
                    }
                }
            }
        }
    }
    (!labels.is_empty()).then_some(labels)
}

/// Statements that can hold a cancellation point but no nested statements
/// (fork branches are separate coroutines):
/// no `break`, `continue` or `return` can leave them before their final
/// cancellation check, so that check covers their points for every
/// enclosing construct. Compound statements keep their points visible.
fn straight_line_statement(statement: &IrStmt) -> bool {
    matches!(
        statement,
        IrStmt::Delay { .. }
            | IrStmt::ClockingCycleWait { .. }
            | IrStmt::WaitEvents { .. }
            | IrStmt::WaitAny { .. }
            | IrStmt::WaitFork
            | IrStmt::Fork { .. }
            | IrStmt::CapturedFork { .. }
            | IrStmt::Expect { .. }
            | IrStmt::DisableTarget { .. }
            | IrStmt::Assign { .. }
            | IrStmt::Call(_)
            | IrStmt::Object(_)
            | IrStmt::StopControl { .. }
    )
}

/// Address of the change marker of the persistent handle object named
/// `c_name`, or `NULL` for storage without one.
fn chandle_marker(model: &crate::sim::ir::IrModel, c_name: &str) -> String {
    model
        .objects
        .iter()
        .find(|object| {
            object.ty == crate::sim::ir::IrObjectType::Chandle && object.c_name == c_name
        })
        .map_or_else(
            || "NULL".to_owned(),
            |object| format!("&{}_llg_dep", object.c_name),
        )
}

fn lhs_two_state(model: &crate::sim::ir::IrModel, lhs: &IrLhs) -> bool {
    match lhs {
        IrLhs::Whole(index) => model.signal(*index).ty.two_state(),
        IrLhs::PackedSelect { two_state, .. }
        | IrLhs::WholeRef { two_state, .. }
        | IrLhs::Ref { two_state, .. } => *two_state,
        IrLhs::TaggedSelect {
            target, two_state, ..
        } => *two_state || lhs_two_state(model, target),
        IrLhs::Bit(index, _, selected_two_state)
        | IrLhs::Part(index, .., selected_two_state)
        | IrLhs::IdxPart(index, .., selected_two_state) => {
            model.signal(*index).ty.two_state() || *selected_two_state
        }
        IrLhs::ArrayElem { arr, .. } => model.array(*arr).two_state,
        IrLhs::Stream { .. } => false,
    }
}
