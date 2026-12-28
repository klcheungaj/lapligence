//! Conservative descriptor escape proof over typed procedure operations.
use super::*;
use crate::IdSet;
use std::rc::Rc;

#[derive(Clone, Default)]
pub(super) struct CellEligibility {
    proven: bool,
    retained: BTreeSet<String>,
    deferred_reads: bool,
    /// The local declarations (`IrStmt::DeclLocal` statements, by address)
    /// whose lexical scope holds no unproven form (`Self::admits`). Shared
    /// with the helpers runs are outlined into.
    admitted: Rc<IdSet<usize>>,
    /// The open lexical scopes while the body is analyzed.
    scopes: Vec<ProofScope>,
}

/// A lexical scope of the analyzed body: the declarations made directly in
/// it and whether an unproven form lies anywhere in it.
#[derive(Clone, Default)]
struct ProofScope {
    declarations: Vec<usize>,
    unproven: bool,
}

/// The identity of a declaration statement for `CellEligibility::admits`:
/// its address, stable while the borrowed IR is emitted.
pub(super) fn declaration_id(statement: &IrStmt) -> usize {
    std::ptr::from_ref(statement) as usize
}

impl CellEligibility {
    pub(super) fn analyze<'s>(ctx: &RCtx<'_>, body: impl IntoIterator<Item = &'s IrStmt>) -> Self {
        let mut result = Self {
            proven: true,
            ..Self::default()
        };
        result.open_scope();
        for statement in body {
            result.statement(ctx, statement);
        }
        result.close_scope();
        result
    }

    /// Whether every local named `name` may live in a frame cell: no form of
    /// the procedure is unproven and none retains the name.
    pub(super) fn permits(&self, name: &str) -> bool {
        self.proven && !self.retained.contains(name)
    }

    /// Whether the local that declaration `declaration` (`declaration_id`)
    /// declares as `name` may live in a frame cell. Beyond `Self::permits`, an
    /// unproven form excludes only the locals of the lexical scopes holding it:
    /// a form names a local only inside the local's scope, since automatic
    /// variables have no hierarchical names (IEEE 1800-2009 6.21), and every
    /// statement list the proof takes as a scope is at least the C scope the
    /// emitter binds its declarations in. A declaration the proof never
    /// reached, inside an unproven form, is not admitted.
    pub(super) fn admits(&self, name: &str, declaration: usize) -> bool {
        !self.retained.contains(name) && (self.proven || self.admitted.contains(&declaration))
    }

    fn open_scope(&mut self) {
        self.scopes.push(ProofScope::default());
    }

    /// Leave the innermost scope: admit its declarations, or pass an
    /// unproven form on to the enclosing scope, which holds it too.
    fn close_scope(&mut self) {
        let Some(scope) = self.scopes.pop() else {
            return;
        };
        if scope.unproven {
            if let Some(outer) = self.scopes.last_mut() {
                outer.unproven = true;
            }
        } else {
            // Unique while the body is analyzed: nothing is copied.
            Rc::make_mut(&mut self.admitted).extend(scope.declarations);
        }
    }

    /// Analyze `body`, a statement list the emitter renders as a C block of
    /// its own (`Frame::block`), as a scope.
    fn scope(&mut self, ctx: &RCtx<'_>, body: &[IrStmt]) {
        self.open_scope();
        self.body(ctx, body);
        self.close_scope();
    }

    fn unproven(&mut self) {
        self.proven = false;
        if let Some(scope) = self.scopes.last_mut() {
            scope.unproven = true;
        }
    }

    pub(super) fn exclude_dependencies(&mut self, dependencies: &[IrDependency]) {
        for dependency in dependencies {
            self.dependency(dependency);
        }
    }

    fn address(&mut self, address: &str) {
        // These are typed binding identities, the same canonical address
        // representation consumed by Frame::address; no C text is inspected.
        if let Some(name) = address.strip_prefix('&') {
            self.retained.insert(name.to_owned());
        }
    }

    fn lhs(&mut self, ctx: &RCtx<'_>, lhs: &IrLhs, retain: bool) {
        if retain {
            match lhs {
                IrLhs::WholeRef { addr, .. } => self.address(addr),
                IrLhs::PackedSelect { target, .. } | IrLhs::TaggedSelect { target, .. } => {
                    self.lhs(ctx, target, true)
                }
                IrLhs::Stream { parts, .. } => {
                    for (part, _) in parts {
                        self.lhs(ctx, part, true);
                    }
                }
                _ => {}
            }
        }
        lhs.expressions(&mut |expression| self.expression(ctx, expression));
    }

    fn dependency(&mut self, dependency: &IrDependency) {
        match dependency {
            IrDependency::Scalar(name)
            | IrDependency::Real(name)
            | IrDependency::SharedCell { local: name, .. }
            | IrDependency::SharedNative { local: name, .. } => {
                self.retained.insert(name.clone());
            }
            IrDependency::PackedRange { storage, .. } => self.dependency(storage),
            _ => {}
        }
    }

    fn sources(&mut self, ctx: &RCtx<'_>, sources: &[(IrWaitSrc, IrEdge)]) {
        for (source, _) in sources {
            match source {
                IrWaitSrc::Sig(name) | IrWaitSrc::Real(name) => {
                    self.retained.insert(name.clone());
                }
                IrWaitSrc::Evaluated {
                    eval,
                    condition,
                    reads,
                }
                | IrWaitSrc::EvaluatedReal {
                    eval,
                    condition,
                    reads,
                } => {
                    for dependency in reads {
                        self.dependency(dependency);
                    }
                    self.helper(ctx, eval);
                    if let Some(condition) = condition {
                        self.helper(ctx, condition);
                    }
                }
                IrWaitSrc::Event(
                    IrEventRef::Static(_) | IrEventRef::Null | IrEventRef::Formal(_),
                ) => {}
                _ => self.unproven(),
            }
        }
    }

    fn helper(&mut self, ctx: &RCtx<'_>, name: &str) {
        let helper = ctx.model.processes.iter().flat_map(|process| &process.pre_fns)
            .chain(ctx.model.funcs.iter().flat_map(|function| &function.pre_fns))
            .find(|helper| matches!(helper,
                IrPreFn::MonEval { c_name, .. } | IrPreFn::RealEval { c_name, .. } if c_name == name));
        // A context-free, read-only evaluator cannot retain the issuer's
        // unrelated locals. Its own typed reads and wait dependencies still
        // exclude any cell whose descriptor it can observe. Captured contexts
        // remain unproven, regardless of whether the dependency list is empty.
        self.deferred_reads = true;
        match helper {
            Some(IrPreFn::MonEval {
                args,
                context: None,
                item: false,
                real_item: false,
                ..
            }) => {
                for expression in args {
                    self.expression(ctx, expression);
                }
            }
            Some(IrPreFn::RealEval {
                value,
                context: None,
                ..
            }) => self.expression(ctx, value),
            _ => self.unproven(),
        }
        self.deferred_reads = false;
    }

    fn arguments(&mut self, ctx: &RCtx<'_>, function: usize, args: &[IrCallArg], dynamic: bool) {
        let callee = &ctx.model.funcs[function];
        // Foreign/dynamic dispatch can retain addresses through unrepresented
        // callbacks. Effects also reject spawning callees: no descendant may
        // borrow a caller cell after the ordinary call has returned.
        if dynamic
            || callee.dpi.is_some()
            || ctx
                .effects
                .of_running(function)
                .contains(crate::sim::execution::ExecutionEffect::Spawn)
        {
            self.unproven();
        }
        // A feed lowered in the caller's scope borrows the caller's cells by
        // address for the duration of the call.
        for capture in callee
            .caller_frame
            .iter()
            .flat_map(|frame| frame.captures())
        {
            if let IrExprKind::LocalRead(name) = capture.initial().kind() {
                self.retained.insert(name.clone());
            }
        }
        for argument in args {
            match argument {
                IrCallArg::Val(value) => self.expression(ctx, value),
                IrCallArg::StringVal(value) => self.string(ctx, value),
                IrCallArg::StringOutAddr(address)
                | IrCallArg::StringRefAddr { addr: address, .. } => self.address(address),
                IrCallArg::OutAddr(address) | IrCallArg::EventSlot(address) => {
                    self.address(address)
                }
                IrCallArg::RefAddr { lhs, read, .. } => {
                    self.lhs(ctx, lhs, true);
                    self.expression(ctx, read);
                }
                IrCallArg::ElementRef(reference) => {
                    reference.expressions(&mut |child| self.expression(ctx, child));
                }
                IrCallArg::OutTemp {
                    name,
                    init,
                    writeback,
                    selector_inits,
                    storage_lhs,
                    storage_read,
                    ..
                } => {
                    self.retained.insert(name.clone());
                    self.lhs(ctx, writeback, true);
                    if let Some(init) = init {
                        self.expression(ctx, init);
                    }
                    if let Some(lhs) = storage_lhs {
                        self.lhs(ctx, lhs, true);
                    }
                    if let Some(value) = storage_read {
                        self.expression(ctx, value);
                    }
                    for (_, _, _, _, value) in selector_inits {
                        self.expression(ctx, value);
                    }
                }
                IrCallArg::EventVal(
                    IrEventRef::Static(_) | IrEventRef::Null | IrEventRef::Formal(_),
                )
                | IrCallArg::EventAddr(IrEventRef::Static(_)) => {}
                // The callee receives a fresh native value; no caller cell
                // address crosses the call.
                IrCallArg::NativeValue(_) => {}
                IrCallArg::NativeLeaves { leaves, .. } => {
                    for leaf in leaves {
                        match &leaf.value {
                            IrNativeLeafExpr::Packed(value) | IrNativeLeafExpr::Real(value) => {
                                self.expression(ctx, value)
                            }
                            IrNativeLeafExpr::String(value) => self.string(ctx, value),
                            IrNativeLeafExpr::Chandle(_) => self.unproven(),
                        }
                    }
                }
                _ => self.unproven(),
            }
        }
    }

    fn expression(&mut self, ctx: &RCtx<'_>, expression: &IrExpr) {
        match &expression.kind {
            IrExprKind::Const(_) | IrExprKind::Fill(_) | IrExprKind::SigRead(_) => {}
            IrExprKind::LocalRead(name) => {
                if self.deferred_reads {
                    self.retained.insert(name.clone());
                }
            }
            IrExprKind::FormalRead(index) => {
                if self.deferred_reads {
                    self.retained.insert(format!("a{index}"));
                }
            }
            IrExprKind::Bin { a, b, .. } | IrExprKind::RealBin { a, b, .. } => {
                self.expression(ctx, a);
                self.expression(ctx, b);
            }
            IrExprKind::Un { a, .. }
            | IrExprKind::RealUn { a, .. }
            | IrExprKind::Resize { a }
            | IrExprKind::Convert { a }
            | IrExprKind::CastToPacked { a }
            | IrExprKind::CastToReal { a, .. }
            | IrExprKind::ToTwoState { a }
            | IrExprKind::BitStreamCast { a, .. }
            | IrExprKind::StreamToFixed { a, .. }
            | IrExprKind::PartSel { base: a, .. }
            | IrExprKind::Stream { value: a, .. } => self.expression(ctx, a),
            IrExprKind::Mux { sel, a, b }
            | IrExprKind::ArrayMux { sel, a, b, .. }
            | IrExprKind::StructMux { sel, a, b, .. } => {
                self.expression(ctx, sel);
                self.expression(ctx, a);
                self.expression(ctx, b);
            }
            IrExprKind::Concat { parts }
            | IrExprKind::Replicate { parts, .. }
            | IrExprKind::Predicate { clauses: parts }
            | IrExprKind::UdpEval { inputs: parts, .. } => {
                for part in parts {
                    self.expression(ctx, part);
                }
            }
            IrExprKind::BitSel { base, idx } => {
                self.expression(ctx, base);
                self.expression(ctx, idx);
            }
            // An element read copies the cell's value out of the array's own
            // storage: only its indices and selects read locals, as operands.
            IrExprKind::ArrayRead {
                indices, elem_sel, ..
            } => {
                for index in indices {
                    self.expression(ctx, index);
                }
                elem_sel.expressions(&mut |select| self.expression(ctx, select));
            }
            IrExprKind::IdxPartSel {
                base,
                base_idx,
                width_expr,
                ..
            } => {
                self.expression(ctx, base);
                self.expression(ctx, base_idx);
                self.expression(ctx, width_expr);
            }
            IrExprKind::Mutation(mutation) => {
                self.lhs(ctx, &mutation.lhs, false);
                self.expression(ctx, &mutation.value);
            }
            IrExprKind::Sequence(sequence) => {
                self.body(ctx, &sequence.statements);
                self.expression(ctx, &sequence.value);
            }
            IrExprKind::CallFn(call) => self.arguments(
                ctx,
                call.f,
                &call.args,
                call.virtual_dispatch || call.virtual_call.is_some() || call.receiver.is_some(),
            ),
            IrExprKind::SysFunc(function) => match &**function {
                IrSysFunc::Time { .. } | IrSysFunc::Realtime { .. } => {}
                IrSysFunc::Clog2(a)
                | IrSysFunc::Bits(a)
                | IrSysFunc::Rtoi(a)
                | IrSysFunc::Itor(a)
                | IrSysFunc::RealToBits(a)
                | IrSysFunc::BitsToReal(a)
                | IrSysFunc::ShortRealToBits(a)
                | IrSysFunc::BitsToShortReal(a)
                | IrSysFunc::BitQuery { arg: a, .. } => self.expression(ctx, a),
                IrSysFunc::Math { args, .. } => {
                    for arg in args {
                        self.expression(ctx, arg);
                    }
                }
                // The process stream draws from values; no address crosses.
                IrSysFunc::Urandom { seed } => {
                    if let Some(seed) = seed {
                        self.expression(ctx, seed);
                    }
                }
                IrSysFunc::UrandomRange { max, min } => {
                    self.expression(ctx, max);
                    if let Some(min) = min {
                        self.expression(ctx, min);
                    }
                }
                _ => self.unproven(),
            },
            // Unproven forms, including VPI, sampling, native access, and
            // opaque fragments, fail closed for every cell in this procedure.
            _ => self.unproven(),
        }
    }

    fn body(&mut self, ctx: &RCtx<'_>, body: &[IrStmt]) {
        for statement in body {
            self.statement(ctx, statement);
        }
    }

    fn string(&mut self, ctx: &RCtx<'_>, value: &IrStringExpr) {
        match value {
            IrStringExpr::Literal(_)
            | IrStringExpr::Read(_)
            | IrStringExpr::LocalRead(_)
            | IrStringExpr::FormalRead(_) => {}
            IrStringExpr::Concat(parts) => {
                for part in parts {
                    self.string(ctx, part);
                }
            }
            IrStringExpr::FromPacked(value) => self.expression(ctx, value),
            IrStringExpr::Repeat(value, count) => {
                self.string(ctx, value);
                self.expression(ctx, count);
            }
            IrStringExpr::Case(value, _) => self.string(ctx, value),
            IrStringExpr::Substr(value, start, end) => {
                self.string(ctx, value);
                self.expression(ctx, start);
                self.expression(ctx, end);
            }
            // Formats values, as a display does, into a string of its own.
            IrStringExpr::Format { format, args, .. } => {
                self.string(ctx, format);
                self.display_args(ctx, args);
            }
            // Compares values.
            IrStringExpr::EnumName { receiver, members } => {
                self.expression(ctx, receiver);
                for member in members {
                    self.expression(ctx, &member.value);
                }
            }
            _ => self.unproven(),
        }
    }

    fn display_args(&mut self, ctx: &RCtx<'_>, args: &[IrDisplayArg]) {
        for arg in args {
            match arg {
                IrDisplayArg::Packed(value)
                | IrDisplayArg::Real(value)
                | IrDisplayArg::Strength(value) => self.expression(ctx, value),
                IrDisplayArg::String(value) | IrDisplayArg::Text(value) => self.string(ctx, value),
            }
        }
    }

    fn delay(&mut self, ctx: &RCtx<'_>, delay: &IrDelay) {
        if let IrDelay::Runtime { value, .. } = delay {
            self.expression(ctx, value);
        }
    }

    fn statement(&mut self, ctx: &RCtx<'_>, statement: &IrStmt) {
        let statement = statement.unlocated();
        match statement {
            IrStmt::Nop
            | IrStmt::Label(_)
            | IrStmt::Goto(_)
            | IrStmt::JumpState(_)
            | IrStmt::Finish
            | IrStmt::FinishControl { .. }
            | IrStmt::StopControl { .. }
            | IrStmt::DisableTarget { .. }
            | IrStmt::DeferredAssertionDisable { .. }
            | IrStmt::QueueProceduralAssertion { .. }
            | IrStmt::DisableFork
            | IrStmt::WaitFork
            | IrStmt::ProgramExit
            | IrStmt::MonitorEnable(_)
            | IrStmt::PrintTimescale { .. }
            | IrStmt::SdfAnnotate { .. } => {}
            // A statement coverage hit counts in a model global only.
            statement if statement.is_statement_hit() => {}
            IrStmt::DeclLocal { init, .. } => {
                if let Some(init) = init {
                    self.expression(ctx, init);
                }
                if let Some(scope) = self.scopes.last_mut() {
                    scope.declarations.push(declaration_id(statement));
                }
            }
            IrStmt::SharedLocal { init, .. } => {
                if let Some(init) = init {
                    self.expression(ctx, init);
                }
            }
            IrStmt::DeclString { init, .. } | IrStmt::SharedString { init, .. } => {
                if let Some(init) = init {
                    self.string(ctx, init);
                }
            }
            IrStmt::Object(object) => match &**object {
                IrObjectStmt::StringAssign(_, value)
                | IrObjectStmt::StringAssignLocal(_, value)
                | IrObjectStmt::StringPrint(value) => self.string(ctx, value),
                // Reads only the current static initializer and constants.
                IrObjectStmt::StaticEffectCheck { .. } => {}
                _ => self.unproven(),
            },
            IrStmt::Block(body)
            | IrStmt::Forever { body }
            | IrStmt::ActivationScope { body, .. } => self.scope(ctx, body),
            IrStmt::Assign { lhs, rhs, nba } => {
                self.lhs(ctx, lhs, *nba);
                self.expression(ctx, rhs);
            }
            IrStmt::DelayedAssign { lhs, rhs, ticks } => {
                self.lhs(ctx, lhs, true);
                self.expression(ctx, rhs);
                self.delay(ctx, ticks);
            }
            IrStmt::Delay { ticks } => self.delay(ctx, ticks),
            IrStmt::If {
                cond, then_, els, ..
            } => {
                self.expression(ctx, cond);
                self.scope(ctx, then_);
                if let Some(body) = els {
                    self.scope(ctx, body);
                }
            }
            IrStmt::While { cond, body } | IrStmt::WaitCond { cond, body, .. } => {
                self.expression(ctx, cond);
                self.scope(ctx, body);
                if let IrStmt::WaitCond { sens, .. } = statement {
                    for dep in sens {
                        self.dependency(dep);
                    }
                }
            }
            IrStmt::Repeat { count, body } => {
                self.expression(ctx, count);
                self.scope(ctx, body);
            }
            // The loop variables of `init` are bound in a C block around the
            // whole loop.
            IrStmt::For {
                init,
                cond,
                incr,
                body,
            } => {
                self.open_scope();
                self.body(ctx, init);
                self.expression(ctx, cond);
                self.scope(ctx, incr);
                self.scope(ctx, body);
                self.close_scope();
            }
            IrStmt::Case { sel, items, .. } => {
                self.expression(ctx, sel);
                for item in items {
                    for value in item.expressions() {
                        self.expression(ctx, value);
                    }
                    self.scope(ctx, item.body());
                }
            }
            IrStmt::WaitAny { sens, .. } => {
                for dep in sens {
                    self.dependency(dep);
                }
            }
            IrStmt::WaitEvents { specs, .. } => self.sources(ctx, specs),
            IrStmt::Call(call) => {
                self.arguments(
                    ctx,
                    call.f,
                    &call.args,
                    call.virtual_dispatch || call.virtual_call.is_some() || call.receiver.is_some(),
                );
                for (lhs, _, _, _) in &call.copyouts {
                    self.lhs(ctx, lhs, false);
                }
                for (_, _, init) in &call.temps {
                    if let Some(init) = init {
                        self.expression(ctx, init);
                    }
                }
            }
            IrStmt::Display { args, .. } => {
                for (value, _) in args {
                    self.expression(ctx, value);
                }
            }
            IrStmt::DisplayTyped {
                args, descriptor, ..
            } => {
                self.display_args(ctx, args);
                if let Some(value) = descriptor {
                    self.expression(ctx, value);
                }
            }
            // The formatter takes values (`Frame::formatted_arguments`) and
            // has consumed them when the call returns; `$fatal` then ends the
            // run, which unwinds the frame like `$finish`.
            IrStmt::Severity { args, .. } => self.display_args(ctx, args),
            IrStmt::Return { value } => {
                if let Some(value) = value {
                    self.expression(ctx, value);
                }
            }
            // Captures, deferred readers, force/inertial sources, clocking,
            // mailbox delivery, native/DPI/VPI and assertion callbacks remain
            // heap-backed until their complete retention graphs are proven.
            _ => self.unproven(),
        }
    }
}

impl Frame<'_, '_> {
    fn cell_storage(&mut self, ty: &str, purpose: &str) -> String {
        let name = self.name(purpose);
        if self.layout.storage() == FrameStorage::CoFrame {
            if let Err(error) = self.layout.declare_required(ty, &name) {
                self.declaration_error.get_or_insert(error);
            }
        } else {
            self.stack_cells
                .push_str(&format!("    {};\n", declaration(ty, &name)));
        }
        name
    }

    /// Whether the proven cell of a local of `width` (0: a real) owns nothing a value
    /// scope must release, so it needs no scope node: a compact descriptor of at most 64
    /// bits keeps its value in the descriptor and a real is a `double`. The proof excludes
    /// every retainer of the cell's address, and without the VPI catalog a packed cell is
    /// written only by `llg_ba_local`/`llg_ba_local_v`, which neither publish nor pin. A catalog model
    /// exposes its automatics, so its cells keep their nodes; the legacy descriptor always
    /// owns heap planes.
    pub(super) fn cell_owns_nothing(&self, width: u32) -> bool {
        !self.ctx.model.vpi_catalog
            && (self.owns_nothing(width)
                || (width == 0
                    && self.ctx.value_backend == crate::sim::value_backend::ValueBackend::Compact))
    }

    /// Whether `address` is the proven cell of a packed local that owns
    /// nothing (`Self::cell_owns_nothing`): its value is its two words under
    /// the static shape of its type, so the body reads and writes it by them.
    pub(super) fn word_cell(&self, address: &str, width: u32) -> bool {
        width != 0 && self.cell_owns_nothing(width) && self.unobserved_cells.contains(address)
    }

    /// The line that stores the owner at `value` (an address), which holds a
    /// value of the type of the local at `address`, into the local: by its
    /// words into a word cell (`Self::word_cell`), which then reaches no
    /// routine by address, else by moving it.
    pub(super) fn move_into_local(
        &self,
        address: &str,
        width: u32,
        signed: bool,
        value: &str,
    ) -> String {
        if self.word_cell(address, width) {
            let shape = format!("{width}, {}", u8::from(signed));
            format!(
                "llg_nv_store_words({address}, LLG_NV_A({value}, {shape}), LLG_NV_B({value}, {shape}), {shape});"
            )
        } else {
            format!("sv4_move({address}, {value});")
        }
    }

    /// The descriptor address through which a routine reads the local at
    /// `address`: where its stores are in line (`Frame::active_locals`), a word
    /// cell's (`Self::word_cell`) is a pooled copy, so the cell's address
    /// reaches no routine and the compiler keeps the cell in registers.
    pub(super) fn local_read_address(&mut self, address: &str, width: u32) -> String {
        if self.active_locals && self.word_cell(address, width) {
            format!(
                "&{}",
                self.pooled_scalar(Pooled::Value, format!("*({address})"))
            )
        } else {
            address.to_owned()
        }
    }

    /// Record the declared two-state local `name` when it lives in a proven
    /// frame cell (`Frame::two_state_cells`) of a model without the VPI
    /// catalog, whose applications could write the cell.
    pub(super) fn note_two_state_cell(&mut self, name: &str) {
        if self.ctx.model.vpi_catalog {
            return;
        }
        if let Some(binding) = self.lookup(name) {
            if binding.two_state && self.unobserved_cells.contains(&binding.address) {
                self.two_state_cells.insert(binding.address);
            }
        }
    }

    /// The proof of `two_state_cells`: a value stored at `address`, one of
    /// them, has been converted to two states.
    pub(super) fn check_two_state_store(&self, address: &str, value: &Value) -> Result<(), String> {
        if value.two_state || !self.two_state_cells.contains(address) {
            return Ok(());
        }
        Err(format!(
            "two-state local cell {address} is stored a value not converted to two states"
        ))
    }

    /// The cell of a local that owns nothing (`Self::cell_owns_nothing`),
    /// registered nowhere, so no exit path has anything to end: a pooled slot
    /// its block releases at its end (`Self::block_cell`). A coroutine's is a
    /// C local unless a suspension lies in the block, so a member's loop
    /// counter is a C value the compiler keeps in a register, and a frame
    /// field otherwise.
    pub(super) fn plain_frame_cell(&mut self, ty: &str) -> String {
        let kind = if ty == "double" {
            Pooled::Double
        } else {
            Pooled::Value
        };
        let cell = self.block_cell(kind);
        // A packed cell needs no zeroing: `Frame::local` puts its default
        // or initial value next, a put that reads nothing of the slot.
        // A compound literal would be a stack object of its own at -O0.
        if ty == "double" {
            self.line(format!("{cell} = 0.0;"));
        }
        format!("&{cell}")
    }

    /// A pooled slot of `kind` for a local's cell or node, which the
    /// innermost block releases at its end (`Frame::end_block`), when its
    /// value scope has ended every node registered in it; outside every block
    /// (a formal) it is held to the end of the body. A frame thus holds as
    /// many cells as are live at once, not one per declaration: a C-stack
    /// frame would otherwise keep every declared cell at -O0, and an
    /// optimized one cannot share the address-taken cells of sibling blocks.
    fn block_cell(&mut self, kind: Pooled) -> String {
        let (id, cell) = self.reserve_cell(kind);
        if let Some(block) = self.block_cells.last_mut() {
            block.push(id);
        }
        cell
    }

    /// The proven cell of a local that owns memory, with the scope node that
    /// destroys it at its block's end and at every unwind (`disable`, process
    /// kill, `$finish`). Outside a VPI catalog model a packed cell's node
    /// stays out of the address index (`llg_value_scope_register_cells`): the
    /// proof excludes every retainer, and its writes are `llg_ba_local`,
    /// which neither publishes nor pins. A catalog model writes its locals
    /// with `llg_ba_from` and lets applications reach them, so its cells stay
    /// indexed.
    /// A C-stack frame pools the node and a packed or real cell
    /// (`Self::block_cell`); a coroutine declares them in its block's layout,
    /// which sibling blocks share.
    pub(super) fn frame_cell(&mut self, ty: &str, destructor: Option<&str>) -> String {
        let pooled = match ty {
            "sv4_t" => Some(Pooled::Value),
            "double" => Some(Pooled::Double),
            _ => None,
        }
        .filter(|_| self.layout.storage() == FrameStorage::CStack);
        let node = if self.layout.storage() == FrameStorage::CStack {
            self.stack_cell_owners = true;
            self.block_cell(Pooled::Node)
        } else {
            self.cell_storage("llg_value_scope_t", "cell_scope")
        };
        let cell = match pooled {
            Some(kind) => self.block_cell(kind),
            None => self.cell_storage(ty, "cell"),
        };
        // A compound literal would be a stack object per site at -O0.
        self.line(format!("memset(&{cell}, 0, sizeof({ty}));"));
        let register = if let Some(destructor) = destructor {
            format!("llg_value_scope_register_object(&{node}, &{cell}, {destructor})")
        } else if self.ctx.model.vpi_catalog {
            format!("llg_value_scope_register(&{node}, &{cell}, 1)")
        } else {
            format!("llg_value_scope_register_cells(&{node}, &{cell}, 1)")
        };
        self.line(format!("(void){register};"));
        format!("&{cell}")
    }
}
