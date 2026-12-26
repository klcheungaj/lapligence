//! Traversal.

use super::*;

// ── Expression walking (every slot, recursively into statements) ─────────────

fn walk_lhs_mut(l: &mut IrLhs, f: &mut impl FnMut(&mut IrExpr)) {
    // `IrLhs::expressions_mut` is exhaustive over the lvalue forms, so a new
    // form fails to compile there until its selector slots are classified.
    l.expressions_mut(&mut |child| walk_expr_mut(child, f));
}

fn walk_call_args_mut(args: &mut [IrCallArg], f: &mut impl FnMut(&mut IrExpr)) {
    for arg in args {
        match arg {
            IrCallArg::Val(e) => walk_expr_mut(e, f),
            IrCallArg::StringVal(value) => {
                value.expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
            IrCallArg::NativeLeaves { leaves, .. } => {
                for leaf in leaves {
                    leaf.expressions_mut(&mut |child| walk_expr_mut(child, f));
                }
            }
            IrCallArg::NativeCall { call, .. } | IrCallArg::RealArrayCall { call, .. } => {
                walk_call_args_mut(&mut call.args, f)
            }
            IrCallArg::OutTemp {
                init,
                writeback,
                storage_lhs,
                storage_read,
                selector_inits,
                ..
            } => {
                if let Some(init) = init {
                    walk_expr_mut(init, f);
                }
                walk_lhs_mut(writeback, f);
                if let Some(storage_lhs) = storage_lhs {
                    walk_lhs_mut(storage_lhs, f);
                }
                if let Some(storage_read) = storage_read {
                    walk_expr_mut(storage_read, f);
                }
                for (_, _, _, _, init) in selector_inits {
                    walk_expr_mut(init, f);
                }
            }
            IrCallArg::OutAddr(_) => {}
            IrCallArg::StringOutAddr(_) | IrCallArg::StringRefAddr { .. } => {}
            IrCallArg::ElementRef(reference) => {
                reference.expressions_mut(&mut |child| walk_expr_mut(child, f))
            }
            IrCallArg::RefAddr { read, lhs, .. } => {
                walk_expr_mut(read, f);
                walk_lhs_mut(lhs, f);
            }
            IrCallArg::StringOutTemp {
                init, storage_read, ..
            } => {
                if let Some(init) = init {
                    init.expressions_mut(&mut |child| walk_expr_mut(child, f));
                }
                if let Some(read) = storage_read {
                    read.expressions_mut(&mut |child| walk_expr_mut(child, f));
                }
            }
            IrCallArg::ChandleVal(value) => {
                value.expressions_mut(&mut |child| walk_expr_mut(child, f))
            }
            IrCallArg::ChandleAddr(_) | IrCallArg::ChandleRefAddr(_) => {}
            IrCallArg::FixedValue(value) => {
                value.expressions_mut(&mut |child| walk_expr_mut(child, f))
            }
            IrCallArg::RealArrayValues(values) | IrCallArg::ContainerValues { values, .. } => {
                for value in values {
                    walk_expr_mut(value, f);
                }
            }
            IrCallArg::FixedArray(_)
            | IrCallArg::RealArray(_)
            | IrCallArg::NativeValue(_)
            | IrCallArg::NativeRefBound
            | IrCallArg::Container(_)
            | IrCallArg::EventVal(_)
            | IrCallArg::EventSlot(_)
            | IrCallArg::EventAddr(_) => {}
        }
    }
}

/// Visit every expression of `e` in post-order, `e` last.
pub(in crate::sim) fn walk_expr_mut(e: &mut IrExpr, f: &mut impl FnMut(&mut IrExpr)) {
    match &mut e.kind {
        IrExprKind::FixedValueCompare { left, right, .. } => {
            left.expressions_mut(&mut |child| walk_expr_mut(child, f));
            right.expressions_mut(&mut |child| walk_expr_mut(child, f));
        }
        IrExprKind::Container(operation) => {
            operation.expressions_mut(&mut |child| walk_expr_mut(child, f))
        }
        IrExprKind::FixedArrayReduce(reduction) => {
            reduction.expressions_mut(&mut |child| walk_expr_mut(child, f))
        }
        IrExprKind::ObjectQuery(query) => {
            query.expressions_mut(&mut |child| walk_expr_mut(child, f))
        }
        IrExprKind::EnumMethod(query) => {
            query.expressions_mut(&mut |child| walk_expr_mut(child, f))
        }
        IrExprKind::Bin { a, b, .. } | IrExprKind::RealBin { a, b, .. } => {
            walk_expr_mut(a, f);
            walk_expr_mut(b, f);
        }
        IrExprKind::Un { a, .. }
        | IrExprKind::RealUn { a, .. }
        | IrExprKind::CastToPacked { a }
        | IrExprKind::Resize { a }
        | IrExprKind::Convert { a }
        | IrExprKind::BitStreamCast { a, .. }
        | IrExprKind::ToTwoState { a }
        | IrExprKind::StreamToFixed { a, .. } => walk_expr_mut(a, f),
        IrExprKind::CastToReal { a, .. } => walk_expr_mut(a, f),
        IrExprKind::Mux { sel, a, b }
        | IrExprKind::ArrayMux { sel, a, b, .. }
        | IrExprKind::StructMux { sel, a, b, .. } => {
            walk_expr_mut(sel, f);
            walk_expr_mut(a, f);
            walk_expr_mut(b, f);
        }
        IrExprKind::UdpEval { inputs: parts, .. }
        | IrExprKind::Predicate { clauses: parts }
        | IrExprKind::Concat { parts }
        | IrExprKind::Replicate { parts, .. } => {
            for p in parts {
                walk_expr_mut(p, f);
            }
        }
        IrExprKind::Pattern(pattern) => {
            walk_expr_mut(&mut pattern.value, f);
            if let Some(constant) = &mut pattern.constant {
                walk_expr_mut(constant, f);
            }
            if let Some(binding) = &mut pattern.binding {
                walk_lhs_mut(binding, f);
            }
            for check in &mut pattern.checks {
                if let Some(constant) = &mut check.constant {
                    walk_expr_mut(constant, f);
                }
                if let Some(binding) = &mut check.binding {
                    walk_lhs_mut(binding, f);
                }
            }
            for binding in &mut pattern.native_bindings {
                if let crate::sim::ir::IrNativeBinding::Value { lhs, .. } = binding {
                    walk_lhs_mut(lhs, f);
                }
                binding.expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
        }
        IrExprKind::Stream { value, .. } => walk_expr_mut(value, f),
        IrExprKind::FixedStream { selector, .. } => walk_stream_selector_mut(selector, f),
        IrExprKind::FixedImageStream {
            image,
            fallback,
            selector,
            ..
        } => {
            walk_expr_mut(image, f);
            walk_expr_mut(fallback, f);
            walk_stream_selector_mut(selector, f);
        }
        IrExprKind::Inside { value, items } => {
            walk_expr_mut(value, f);
            for item in items {
                match item {
                    IrInsideItem::Value(item) => walk_expr_mut(item, f),
                    IrInsideItem::Range { low, high } => {
                        walk_expr_mut(low, f);
                        walk_expr_mut(high, f);
                    }
                    IrInsideItem::OpenRange { low, high } => {
                        if let Some(low) = low {
                            walk_expr_mut(low, f);
                        }
                        if let Some(high) = high {
                            walk_expr_mut(high, f);
                        }
                    }
                    IrInsideItem::Array(array) => {
                        array.expressions_mut(&mut |child| walk_expr_mut(child, f))
                    }
                    IrInsideItem::Cells(cells) => {
                        cells.expressions_mut(&mut |child| walk_expr_mut(child, f))
                    }
                    IrInsideItem::FixedArray { value, .. } => walk_expr_mut(value, f),
                }
            }
        }
        IrExprKind::BitSel { base, idx } => {
            walk_expr_mut(base, f);
            walk_expr_mut(idx, f);
        }
        IrExprKind::PartSel { base, .. } => walk_expr_mut(base, f),
        IrExprKind::IdxPartSel {
            base,
            base_idx,
            width_expr,
            ..
        } => {
            walk_expr_mut(base, f);
            walk_expr_mut(base_idx, f);
            walk_expr_mut(width_expr, f);
        }
        IrExprKind::ArrayRead {
            indices, elem_sel, ..
        } => {
            for i in indices {
                walk_expr_mut(i, f);
            }
            elem_sel.expressions_mut(&mut |idx| walk_expr_mut(idx, f));
        }
        IrExprKind::CallFn(call) => {
            walk_call_args_mut(&mut call.args, f);
            if let Some(receiver) = &mut call.receiver {
                receiver.expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
            if let Some(virtual_call) = &mut call.virtual_call {
                virtual_call
                    .receiver
                    .expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
        }
        IrExprKind::MatchCall(action) => {
            for capture in action.captures_mut() {
                walk_expr_mut(capture.initial_mut(), f);
            }
        }
        IrExprKind::Mutation(mutation) => {
            walk_lhs_mut(&mut mutation.lhs, f);
            walk_expr_mut(&mut mutation.value, f);
        }
        IrExprKind::Sequence(sequence) => {
            walk_stmts_mut(&mut sequence.statements, f);
            walk_expr_mut(&mut sequence.value, f);
        }
        IrExprKind::TaggedSelect { base, steps, .. } => {
            walk_expr_mut(base, f);
            for step in steps {
                walk_expr_mut(&mut step.selection.base, f);
            }
        }
        IrExprKind::DynamicCast(cast) => {
            walk_lhs_mut(&mut cast.lhs, f);
            walk_expr_mut(&mut cast.rhs, f);
            if let Some(source) = &mut cast.class_source {
                source.expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
            for value in &mut cast.valid_values {
                walk_expr_mut(value, f);
            }
        }
        IrExprKind::EventTriggered(event) => {
            event.expressions_mut(&mut |child| walk_expr_mut(child, f))
        }
        IrExprKind::FixedArrayCompare { .. }
        | IrExprKind::Const(_)
        | IrExprKind::SigRead(_)
        | IrExprKind::UdpState(_)
        | IrExprKind::LocalRead(_)
        | IrExprKind::FormalRead(_)
        | IrExprKind::RuntimeQuery(_)
        | IrExprKind::Fill(_)
        | IrExprKind::Verbatim { .. } => {}
        IrExprKind::SysFunc(sf) => match &mut **sf {
            IrSysFunc::TestPlusArgs { pattern } => {
                pattern.expressions_mut(&mut |expression| walk_expr_mut(expression, f))
            }
            IrSysFunc::ValuePlusArgs { format, target } => {
                format.expressions_mut(&mut |expression| walk_expr_mut(expression, f));
                match target {
                    crate::sim::ir::IrPlusArgTarget::Packed { lhs, .. }
                    | crate::sim::ir::IrPlusArgTarget::Real { lhs, .. } => walk_lhs_mut(lhs, f),
                    crate::sim::ir::IrPlusArgTarget::String { .. } => {}
                    crate::sim::ir::IrPlusArgTarget::Element { read, .. } => walk_expr_mut(read, f),
                }
            }
            IrSysFunc::CoverageCounts {
                query,
                covered,
                total,
            } => {
                if let Some(record) = query.chandle_mut() {
                    record.expressions_mut(&mut |child| walk_expr_mut(child, f));
                }
                for target in [covered, total] {
                    match target {
                        crate::sim::ir::IrPlusArgTarget::Packed { lhs, .. }
                        | crate::sim::ir::IrPlusArgTarget::Real { lhs, .. } => walk_lhs_mut(lhs, f),
                        crate::sim::ir::IrPlusArgTarget::String { .. } => {}
                        crate::sim::ir::IrPlusArgTarget::Element { read, .. } => {
                            walk_expr_mut(read, f)
                        }
                    }
                }
            }
            IrSysFunc::System(Some(command)) => {
                command.expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
            IrSysFunc::CoverageApi(call) => {
                call.expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
            IrSysFunc::System(None) => {}
            IrSysFunc::VpiCall { args, .. } => {
                for arg in args {
                    walk_expr_mut(arg, f);
                }
            }
            IrSysFunc::LegacyRandom { seed, args, .. } => {
                if let Some(seed) = seed {
                    walk_lhs_mut(seed, f);
                }
                for arg in args {
                    walk_expr_mut(arg, f);
                }
            }
            IrSysFunc::Urandom { seed } => {
                if let Some(seed) = seed {
                    walk_expr_mut(seed, f);
                }
            }
            IrSysFunc::UrandomRange { max, min } => {
                walk_expr_mut(max, f);
                if let Some(min) = min {
                    walk_expr_mut(min, f);
                }
            }
            IrSysFunc::Clog2(a)
            | IrSysFunc::Bits(a)
            | IrSysFunc::BitQuery { arg: a, .. }
            | IrSysFunc::Rtoi(a)
            | IrSysFunc::Itor(a)
            | IrSysFunc::RealToBits(a)
            | IrSysFunc::BitsToReal(a)
            | IrSysFunc::ShortRealToBits(a)
            | IrSysFunc::BitsToShortReal(a) => walk_expr_mut(a, f),
            IrSysFunc::RandJoinPick { lengths, ratio } => {
                for length in lengths {
                    walk_expr_mut(length, f);
                }
                walk_expr_mut(ratio, f);
            }
            IrSysFunc::Randcase { weights, .. } => {
                for weight in weights {
                    walk_expr_mut(weight, f);
                }
            }
            IrSysFunc::RandStep { stream, .. } => {
                if let Some(stream) = stream {
                    stream.expressions_mut(&mut |expression| walk_expr_mut(expression, f));
                }
            }
            IrSysFunc::RandCallReady { .. }
            | IrSysFunc::RandValue { .. }
            | IrSysFunc::RandCyclic { .. } => {}
            IrSysFunc::RandInst { inst, index, .. } => {
                if let Some(inst) = inst {
                    walk_expr_mut(inst, f);
                }
                if let Some(index) = index {
                    walk_expr_mut(index, f);
                }
            }
            IrSysFunc::Math { args, .. } => {
                for arg in args {
                    walk_expr_mut(arg, f);
                }
            }
            IrSysFunc::QFull { q_id, status } => {
                walk_expr_mut(q_id, f);
                walk_lhs_mut(status, f);
            }
            IrSysFunc::Time { .. } | IrSysFunc::Realtime { .. } => {}
            IrSysFunc::FileOpen { path, mode } => {
                path.expressions_mut(&mut |expression| walk_expr_mut(expression, f));
                if let Some(mode) = mode {
                    mode.expressions_mut(&mut |expression| walk_expr_mut(expression, f));
                }
            }
            IrSysFunc::FileTell(descriptor) | IrSysFunc::FileEof(descriptor) => {
                walk_expr_mut(descriptor, f)
            }
            IrSysFunc::FileSeek {
                descriptor,
                offset,
                operation,
            } => {
                walk_expr_mut(descriptor, f);
                walk_expr_mut(offset, f);
                walk_expr_mut(operation, f);
            }
            IrSysFunc::FileInput(input) => {
                input.expressions_mut(&mut |expression| walk_expr_mut(expression, f));
            }
            IrSysFunc::Sampled(call) => walk_expr_mut(&mut call.argument, f),
        },
    }
    f(e);
}

/// Visit every expression slot of one statement (recursively).
fn walk_stmt_mut(s: &mut IrStmt, f: &mut impl FnMut(&mut IrExpr)) {
    let s = s.unlocated_mut();
    for value in s.delay_expressions_mut() {
        walk_expr_mut(value, f);
    }
    match s {
        IrStmt::FixedValueAssign { dst, src, .. } => {
            src.expressions_mut(&mut |child| walk_expr_mut(child, f));
            for selector in &mut dst.selectors {
                walk_expr_mut(&mut selector.value, f);
            }
        }
        IrStmt::System(Some(command)) => {
            command.expressions_mut(&mut |child| walk_expr_mut(child, f));
        }
        IrStmt::VpiCall { args, .. } | IrStmt::UdpStep { inputs: args, .. } => {
            for arg in args {
                walk_expr_mut(arg, f);
            }
        }
        IrStmt::SwitchControl { state, .. } => walk_expr_mut(state, f),
        IrStmt::MemoryAccess(task) => {
            if let Some(lhs) = task.image_target_mut() {
                walk_lhs_mut(lhs, f);
            }
            task.expressions_mut(&mut |child| walk_expr_mut(child, f));
        }
        IrStmt::Memory {
            path,
            text,
            view,
            start,
            finish,
            ..
        } => {
            path.expressions_mut(&mut |child| walk_expr_mut(child, f));
            for selector in &mut view.selectors {
                walk_expr_mut(&mut selector.value, f);
            }
            if let Some(start) = start {
                walk_expr_mut(start, f);
            }
            if let Some(finish) = finish {
                walk_expr_mut(finish, f);
            }
            if let Some(text) = text {
                text.expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
        }
        IrStmt::Container(operation) => {
            operation.expressions_mut(&mut |child| walk_expr_mut(child, f))
        }
        IrStmt::StreamAssign {
            source, targets, ..
        } => {
            walk_expr_mut(source, f);
            for target in targets {
                match target {
                    IrStreamTarget::Packed { lhs, .. } => walk_lhs_mut(lhs, f),
                    IrStreamTarget::Container { selector, .. } => {
                        if let Some(selector) = selector {
                            walk_stream_selector_mut(selector, f);
                        }
                    }
                    IrStreamTarget::FixedSelector { selector, .. } => {
                        walk_stream_selector_mut(selector, f);
                    }
                    IrStreamTarget::FixedImageSelector {
                        target, selector, ..
                    } => {
                        walk_lhs_mut(target, f);
                        walk_stream_selector_mut(selector, f);
                    }
                }
            }
        }
        IrStmt::Object(operation) => {
            operation.expressions_mut(&mut |child| walk_expr_mut(child, f))
        }
        IrStmt::InterfaceBind(binding) => {
            binding.expressions_mut(&mut |child| walk_expr_mut(child, f))
        }
        IrStmt::PlusArg(expression) => walk_expr_mut(expression, f),
        IrStmt::RandomSeed { seed } => walk_expr_mut(seed, f),
        IrStmt::Randomize(operation) => {
            for expression in operation.expressions_mut() {
                walk_expr_mut(expression, f);
            }
            for handle in operation.chandles_mut() {
                handle.expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
        }
        IrStmt::Coverage(operation) => {
            for expression in operation.expressions_mut() {
                walk_expr_mut(expression, f);
            }
            for value in operation.strings_mut() {
                value.expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
            for handle in operation.chandles_mut() {
                handle.expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
        }
        IrStmt::RandomStateSet { state } => {
            state.expressions_mut(&mut |child| walk_expr_mut(child, f));
        }
        IrStmt::Block(b)
        | IrStmt::Forever { body: b }
        | IrStmt::ActivationScope { body: b, .. } => walk_stmts_mut(b, f),
        IrStmt::Repeat { count, body } => {
            walk_expr_mut(count, f);
            walk_stmts_mut(body, f);
        }
        IrStmt::ClockingCycleWait { count, specs, .. } => {
            walk_expr_mut(count, f);
            for (source, _) in specs {
                walk_wait_src_mut(source, f);
            }
        }
        IrStmt::DeclLocal {
            init: Some(init), ..
        }
        | IrStmt::SharedLocal {
            init: Some(init), ..
        } => walk_expr_mut(init, f),
        IrStmt::FixedArrayFill { value, .. } => walk_expr_mut(value, f),
        IrStmt::FixedArrayOrder(order) => {
            order.expressions_mut(&mut |child| walk_expr_mut(child, f))
        }
        IrStmt::RealArrayOrder(order) => {
            order.expressions_mut(&mut |child| walk_expr_mut(child, f))
        }
        IrStmt::ClockingDrive {
            lhs,
            rhs,
            cycles,
            specs,
            ..
        } => {
            walk_lhs_mut(lhs, f);
            walk_expr_mut(rhs, f);
            if let Some(cycles) = cycles {
                walk_expr_mut(cycles, f);
            }
            for (source, _) in specs {
                walk_wait_src_mut(source, f);
            }
        }
        IrStmt::Assign { lhs, rhs, .. }
        | IrStmt::DelayedAssign { lhs, rhs, .. }
        | IrStmt::InertialAssign { lhs, rhs, .. } => {
            walk_lhs_mut(lhs, f);
            walk_expr_mut(rhs, f);
        }
        IrStmt::InertialEnable(enable) => {
            walk_lhs_mut(&mut enable.zero_lhs, f);
            walk_expr_mut(&mut enable.zero_rhs, f);
            walk_lhs_mut(&mut enable.one_lhs, f);
            walk_expr_mut(&mut enable.one_rhs, f);
        }
        IrStmt::Stochastic(operation) => match operation.as_mut() {
            IrStochasticStmt::Initialize {
                q_id,
                q_type,
                max_length,
                status,
            } => {
                walk_expr_mut(q_id, f);
                walk_expr_mut(q_type, f);
                walk_expr_mut(max_length, f);
                walk_lhs_mut(status, f);
            }
            IrStochasticStmt::Add {
                q_id,
                job_id,
                inform_id,
                status,
            } => {
                walk_expr_mut(q_id, f);
                walk_expr_mut(job_id, f);
                walk_expr_mut(inform_id, f);
                walk_lhs_mut(status, f);
            }
            IrStochasticStmt::Remove {
                q_id,
                job_id,
                inform_id,
                status,
            } => {
                walk_expr_mut(q_id, f);
                walk_lhs_mut(job_id, f);
                walk_lhs_mut(inform_id, f);
                walk_lhs_mut(status, f);
            }
            IrStochasticStmt::Exam {
                q_id,
                stat_code,
                stat_value,
                status,
            } => {
                walk_expr_mut(q_id, f);
                walk_expr_mut(stat_code, f);
                walk_lhs_mut(stat_value, f);
                walk_lhs_mut(status, f);
            }
        },
        IrStmt::NonblockingEventAssignWhen {
            lhs,
            rhs,
            repeat,
            captures,
            specs,
            ..
        } => {
            walk_lhs_mut(lhs, f);
            walk_expr_mut(rhs, f);
            if let Some(repeat) = repeat {
                walk_expr_mut(repeat, f);
            }
            for (source, _) in specs {
                walk_wait_src_mut(source, f);
            }
            for capture in captures {
                walk_expr_mut(capture.initial_mut(), f);
            }
        }
        IrStmt::DelayedStringAssign { rhs, .. } => {
            rhs.expressions_mut(&mut |expr| walk_expr_mut(expr, f));
        }
        IrStmt::DelayedChandleAssign { rhs, .. } => {
            rhs.expressions_mut(&mut |expr| walk_expr_mut(expr, f));
        }
        IrStmt::If {
            cond, then_, els, ..
        } => {
            walk_expr_mut(cond, f);
            walk_stmts_mut(then_, f);
            if let Some(els) = els {
                walk_stmts_mut(els, f);
            }
        }
        IrStmt::ImmediateAssertion {
            condition,
            if_true,
            if_false,
            ..
        } => {
            walk_expr_mut(condition, f);
            if let Some(if_true) = if_true {
                walk_stmts_mut(if_true, f);
            }
            if let Some(if_false) = if_false {
                walk_stmts_mut(if_false, f);
            }
        }
        IrStmt::DeferredImmediateAssertion {
            condition,
            if_true,
            if_false,
            ..
        } => {
            walk_expr_mut(condition, f);
            for action in if_true.iter_mut().chain(if_false.iter_mut()) {
                for capture in action.captures_mut() {
                    walk_expr_mut(capture.initial_mut(), f);
                }
            }
        }
        IrStmt::While { cond, body } => {
            walk_expr_mut(cond, f);
            walk_stmts_mut(body, f);
        }
        IrStmt::WaitCond { cond, body, .. } => {
            walk_expr_mut(cond, f);
            walk_stmts_mut(body, f);
        }
        IrStmt::WaitEventTriggered { event, body, .. } => {
            event.expressions_mut(&mut |child| walk_expr_mut(child, f));
            walk_stmts_mut(body, f);
        }
        IrStmt::WaitOrder {
            events,
            success,
            failure,
            ..
        } => {
            for event in events {
                event.expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
            walk_stmts_mut(success, f);
            walk_stmts_mut(failure, f);
        }
        IrStmt::For {
            init,
            cond,
            incr,
            body,
        } => {
            walk_stmts_mut(init, f);
            walk_expr_mut(cond, f);
            walk_stmts_mut(incr, f);
            walk_stmts_mut(body, f);
        }
        IrStmt::Case { sel, items, .. } => {
            walk_expr_mut(sel, f);
            for item in items {
                for e in &mut item.exprs {
                    walk_expr_mut(e, f);
                }
                walk_stmts_mut(&mut item.body, f);
            }
        }
        IrStmt::CapturedFork { branches, .. } => {
            for branch in branches {
                for capture in &mut branch.captures {
                    walk_expr_mut(capture.initial_mut(), f);
                }
            }
        }
        IrStmt::Force { lhs, value, .. } => {
            walk_lhs_mut(lhs, f);
            walk_expr_mut(value, f);
        }
        IrStmt::Display { args, .. } => {
            for (e, _) in args {
                walk_expr_mut(e, f);
            }
        }
        IrStmt::DisplayTyped {
            args, descriptor, ..
        } => {
            for arg in args {
                arg.expressions_mut(&mut |expression| walk_expr_mut(expression, f));
            }
            if let Some(descriptor) = descriptor {
                walk_expr_mut(descriptor, f);
            }
        }
        IrStmt::Severity { args, .. } => {
            for arg in args {
                arg.expressions_mut(&mut |expression| walk_expr_mut(expression, f));
            }
        }
        IrStmt::AssertionControl { args, .. } => {
            for arg in args {
                walk_expr_mut(arg, f);
            }
        }
        IrStmt::MonitorSet {
            descriptor: Some(descriptor),
            ..
        }
        | IrStmt::FileControl {
            descriptor: Some(descriptor),
            ..
        } => walk_expr_mut(descriptor, f),
        IrStmt::TimeFormat {
            units,
            precision,
            suffix,
            minimum_field_width,
        } => {
            walk_expr_mut(units, f);
            walk_expr_mut(precision, f);
            walk_expr_mut(minimum_field_width, f);
            suffix.expressions_mut(&mut |expression| walk_expr_mut(expression, f));
        }
        IrStmt::WaveLimit(limit) => walk_expr_mut(limit, f),
        IrStmt::WaveFileValue(path) => {
            path.expressions_mut(&mut |expression| walk_expr_mut(expression, f))
        }
        IrStmt::Call(call) => {
            walk_call_args_mut(&mut call.args, f);
            if let Some(receiver) = &mut call.receiver {
                receiver.expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
            if let Some(virtual_call) = &mut call.virtual_call {
                virtual_call
                    .receiver
                    .expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
            // Temp initializers and copy-out select indices are expression
            // slots of the call node.
            for (_, _, init) in &mut call.temps {
                if let Some(init) = init {
                    walk_expr_mut(init, f);
                }
            }
            for (lh, ..) in &mut call.copyouts {
                walk_lhs_mut(lh, f);
            }
        }
        IrStmt::Return { value: Some(value) } => walk_expr_mut(value, f),
        IrStmt::Release { lhs } => walk_lhs_mut(lhs, f),
        IrStmt::DeclString { init, .. } | IrStmt::SharedString { init, .. } => {
            if let Some(init) = init {
                init.expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
        }
        IrStmt::EventAssign { target, source } => {
            target.expressions_mut(&mut |child| walk_expr_mut(child, f));
            if let Some(source) = source {
                source.expressions_mut(&mut |child| walk_expr_mut(child, f));
            }
        }
        IrStmt::EventCapture { source: ev, .. }
        | IrStmt::EventTrigger { ev }
        | IrStmt::ClockingEventTrigger { ev }
        | IrStmt::NonblockingEventTrigger { ev, .. } => {
            ev.expressions_mut(&mut |child| walk_expr_mut(child, f));
        }
        IrStmt::NonblockingEventTriggerWhen {
            ev, specs, repeat, ..
        } => {
            ev.expressions_mut(&mut |child| walk_expr_mut(child, f));
            for (source, _) in specs {
                walk_wait_src_mut(source, f);
            }
            if let Some(repeat) = repeat {
                walk_expr_mut(repeat, f);
            }
        }
        IrStmt::WaitEvents { specs, .. } => {
            for (source, _) in specs {
                walk_wait_src_mut(source, f);
            }
        }
        // `unlocated_mut` above already stripped the wrapper.
        IrStmt::Located { statement, .. } => walk_stmt_mut(statement, f),
        IrStmt::QueueProceduralAssertion { captures, .. } | IrStmt::Expect { captures, .. } => {
            for capture in captures {
                walk_expr_mut(capture, f);
            }
        }
        // Statements with no expression slot: storage, scope and process
        // control by index or name, constant payloads and markers.
        IrStmt::FixedArrayCopy { .. }
        | IrStmt::FixedArrayDeclare(_)
        | IrStmt::FixedArraySharedDeclare(_)
        | IrStmt::NativeValueDeclare(_)
        | IrStmt::NativeValueSharedDeclare(_)
        | IrStmt::NativeValueCopy { .. }
        | IrStmt::EventDeclare { .. }
        | IrStmt::Delay { .. }
        | IrStmt::ClockingSample { .. }
        | IrStmt::SampledClockTick { .. }
        | IrStmt::AssertionClockPulse { .. }
        | IrStmt::WaitAny { .. }
        | IrStmt::Fork { .. }
        | IrStmt::DisableTarget { .. }
        | IrStmt::DeferredAssertionDisable { .. }
        | IrStmt::WaitFork
        | IrStmt::DisableFork
        | IrStmt::MonitorEnable(_)
        | IrStmt::WaveFile(_)
        | IrStmt::WaveDumpVars(_)
        | IrStmt::WaveOn
        | IrStmt::WaveOff
        | IrStmt::WaveDumpAll
        | IrStmt::WaveFlush
        | IrStmt::WaveIgnored { .. }
        | IrStmt::Finish
        | IrStmt::FinishControl { .. }
        | IrStmt::ProgramExit
        | IrStmt::StopControl { .. }
        | IrStmt::PrintTimescale { .. }
        | IrStmt::SdfAnnotate { .. }
        | IrStmt::Label(_)
        | IrStmt::Goto(_)
        | IrStmt::JumpState(_)
        | IrStmt::Nop
        // Its delay expressions are walked with every statement's.
        | IrStmt::SetNetDelay { .. }
        // Sources live in `IrModel::module_paths`, not in the statement.
        | IrStmt::ModulePathStamp { .. }
        // Terminals and conditions live in `IrModel::timing_checks`.
        | IrStmt::TimingCheckStep
        | IrStmt::System(None)
        | IrStmt::DeclLocal { init: None, .. }
        | IrStmt::SharedLocal { init: None, .. }
        | IrStmt::MonitorSet {
            descriptor: None, ..
        }
        | IrStmt::FileControl {
            descriptor: None, ..
        }
        | IrStmt::Return { value: None } => {}
    }
}

fn walk_wait_src_mut(source: &mut IrWaitSrc, f: &mut impl FnMut(&mut IrExpr)) {
    match source {
        IrWaitSrc::Event(event) | IrWaitSrc::FilteredEvent { event, .. } => {
            event.expressions_mut(&mut |child| walk_expr_mut(child, f));
        }
        IrWaitSrc::Evaluated { .. }
        | IrWaitSrc::EvaluatedReal { .. }
        | IrWaitSrc::Sig(_)
        | IrWaitSrc::Real(_)
        | IrWaitSrc::RefFormal { .. }
        | IrWaitSrc::NativeRefFormal { .. }
        | IrWaitSrc::SharedNative { .. } => {}
    }
}

fn walk_stream_selector_mut(selector: &mut IrStreamSelector, f: &mut impl FnMut(&mut IrExpr)) {
    match selector {
        IrStreamSelector::Index(index) => walk_expr_mut(index, f),
        IrStreamSelector::Range { left, right } => {
            walk_expr_mut(left, f);
            walk_expr_mut(right, f);
        }
        IrStreamSelector::Indexed { base, width, .. } => {
            walk_expr_mut(base, f);
            walk_expr_mut(width, f);
        }
    }
}

pub(in crate::sim) fn walk_stmts_mut(stmts: &mut [IrStmt], f: &mut impl FnMut(&mut IrExpr)) {
    for s in stmts {
        walk_stmt_mut(s, f);
    }
}

fn walk_pre_fn_mut(pre: &mut IrPreFn, f: &mut impl FnMut(&mut IrExpr)) {
    match pre {
        IrPreFn::Branch { body, .. } => walk_stmts_mut(body, f),
        IrPreFn::CapturedBranch { captures, body, .. } => {
            for capture in captures {
                walk_expr_mut(capture.initial_mut(), f);
            }
            walk_stmts_mut(body, f);
        }
        IrPreFn::MonEval { args, context, .. } => {
            for e in args {
                walk_expr_mut(e, f);
            }
            if let Some(context) = context {
                for capture in context.captures_mut() {
                    walk_expr_mut(capture.initial_mut(), f);
                }
            }
        }
        IrPreFn::EventAssign {
            captures, lhs, rhs, ..
        } => {
            for capture in captures {
                walk_expr_mut(capture.initial_mut(), f);
            }
            walk_lhs_mut(lhs, f);
            walk_expr_mut(rhs, f);
        }
        IrPreFn::DeferredAssertion { captures, body, .. } => {
            for capture in captures {
                walk_expr_mut(capture.initial_mut(), f);
            }
            walk_stmts_mut(body, f);
        }
        IrPreFn::DisplayEval { args, prelude, .. } => {
            for arg in args {
                arg.expressions_mut(&mut |expression| walk_expr_mut(expression, f));
            }
            walk_stmts_mut(prelude, f);
        }
        IrPreFn::MonitorReads { .. } => {}
        IrPreFn::RealEval { value, context, .. } => {
            walk_expr_mut(value, f);
            if let Some(context) = context {
                for capture in context.captures_mut() {
                    walk_expr_mut(capture.initial_mut(), f);
                }
            }
        }
        IrPreFn::ForceEval { value, .. } => walk_expr_mut(value, f),
    }
}

pub(in crate::sim) fn walk_model_exprs_mut(model: &mut IrModel, f: &mut impl FnMut(&mut IrExpr)) {
    for access in &mut model.native_accesses {
        access
            .receiver
            .expressions_mut(&mut |expr| walk_expr_mut(expr, f));
    }
    for allocation in &mut model.class_allocations {
        walk_stmts_mut(&mut allocation.body, f);
    }
    for func in &mut model.funcs {
        for local in &mut func.locals {
            if let Some(initial) = &mut local.initial {
                walk_expr_mut(initial, f);
            }
        }
        for pre in &mut func.pre_fns {
            walk_pre_fn_mut(pre, f);
        }
        walk_stmts_mut(&mut func.body, f);
    }
    for p in &mut model.processes {
        for pre in &mut p.pre_fns {
            walk_pre_fn_mut(pre, f);
        }
        walk_stmts_mut(&mut p.body, f);
    }
    for redrive in &mut model.redrives {
        if let crate::sim::ir::IrRedriveAction::Evaluate(body) = &mut redrive.action {
            walk_stmts_mut(body, f);
        }
    }
    for step in &mut model.init_steps {
        match step {
            crate::sim::ir::IrInitStep::Initialize(initialization) => {
                if let crate::sim::ir::IrInitTarget::Fixed(lhs) = &mut initialization.target {
                    walk_lhs_mut(lhs, f);
                }
                walk_expr_mut(&mut initialization.value, f);
            }
            crate::sim::ir::IrInitStep::Execute { body, .. } => {
                walk_stmts_mut(std::slice::from_mut(body.as_mut()), f);
            }
            crate::sim::ir::IrInitStep::FillArrayX(_)
            | crate::sim::ir::IrInitStep::FillArrayZ(_)
            | crate::sim::ir::IrInitStep::SetArrayElem { .. }
            | crate::sim::ir::IrInitStep::SetScalar { .. }
            | crate::sim::ir::IrInitStep::RegisterSampled(_)
            | crate::sim::ir::IrInitStep::RegisterSampledHistory { .. }
            | crate::sim::ir::IrInitStep::StaticScopeEnter { .. }
            | crate::sim::ir::IrInitStep::StaticScopeLeave
            | crate::sim::ir::IrInitStep::WriteNet { .. } => {}
        }
    }
    for assertion in &mut model.assertions {
        if let Some(condition) = &mut assertion.abort_condition {
            walk_expr_mut(condition, f);
        }
        if let Some(antecedent) = &mut assertion.antecedent {
            walk_expr_mut(antecedent, f);
        }
        if let Some(consequent) = &mut assertion.consequent {
            walk_expr_mut(consequent, f);
        }
        if let Some(sequence) = &mut assertion.antecedent_sequence {
            for atom in &mut sequence.atoms {
                walk_expr_mut(atom, f);
            }
            for item in &mut sequence.match_items {
                walk_expr_mut(item, f);
            }
            for initializer in &mut sequence.initializers {
                walk_expr_mut(initializer, f);
            }
        }
        if let Some(sequence) = &mut assertion.consequent_sequence {
            for atom in &mut sequence.atoms {
                walk_expr_mut(atom, f);
            }
            for item in &mut sequence.match_items {
                walk_expr_mut(item, f);
            }
            for initializer in &mut sequence.initializers {
                walk_expr_mut(initializer, f);
            }
        }
        if let Some(property) = &mut assertion.property {
            for atom in &mut property.atoms {
                walk_expr_mut(atom, f);
            }
            for sequence in &mut property.sequences {
                for atom in &mut sequence.atoms {
                    walk_expr_mut(atom, f);
                }
                for item in &mut sequence.match_items {
                    walk_expr_mut(item, f);
                }
                for initializer in &mut sequence.initializers {
                    walk_expr_mut(initializer, f);
                }
            }
        }
    }
    for clock in &mut model.sampled_clocks {
        if let Some(gate) = &mut clock.gate {
            walk_expr_mut(gate, f);
        }
    }
    for domain in &mut model.sampled_domains {
        walk_expr_mut(&mut domain.sample, f);
    }
    for set in &mut model.module_paths {
        for condition in &mut set.conditions {
            walk_expr_mut(condition, f);
        }
    }
    for set in &mut model.timing_checks {
        for condition in &mut set.conditions {
            walk_expr_mut(condition, f);
        }
    }
}

pub(super) fn walk_execution_exprs_mut(
    processes: &mut [ExecutionProcess],
    f: &mut impl FnMut(&mut IrExpr),
) {
    for process in processes {
        for block in &mut process.blocks {
            walk_stmts_mut(&mut block.operations, f);
        }
    }
}

// ── Storage names (the text by which the IR names packed and real storage) ──

/// Apply `f` to every storage name the model holds as text: the name of each
/// scalar, real and packed-range dependency, named wait source and clocking
/// history source. Every other reference to a signal is its index, so a
/// signal whose storage changes is renamed here and nowhere else.
pub(in crate::sim) fn walk_storage_names_mut(model: &mut IrModel, f: &mut impl FnMut(&mut String)) {
    model.clocking_history = std::mem::take(&mut model.clocking_history)
        .into_iter()
        .map(|mut name| {
            f(&mut name);
            name
        })
        .collect();
    for process in &mut model.processes {
        if let crate::sim::ir::IrShape::SensLoop { reads } = &mut process.shape {
            dependency_names_mut(reads, f);
        }
        dependency_names_mut(&mut process.writes, f);
        if let Some(reads) = &mut process.member_reads {
            dependency_names_mut(reads, f);
        }
        for pre in &mut process.pre_fns {
            pre_fn_names_mut(pre, f);
        }
        stmts_names_mut(&mut process.body, f);
    }
    for func in &mut model.funcs {
        for pre in &mut func.pre_fns {
            pre_fn_names_mut(pre, f);
        }
        stmts_names_mut(&mut func.body, f);
    }
    for allocation in &mut model.class_allocations {
        stmts_names_mut(&mut allocation.body, f);
    }
    for redrive in &mut model.redrives {
        if let crate::sim::ir::IrRedriveAction::Evaluate(body) = &mut redrive.action {
            stmts_names_mut(body, f);
        }
    }
    for step in &mut model.init_steps {
        if let crate::sim::ir::IrInitStep::Execute { body, .. } = step {
            stmt_names_mut(body, f);
        }
    }
    // Statements inside expressions (`IrExprKind::Sequence`), at any depth.
    walk_model_exprs_mut(model, &mut |expression| {
        if let IrExprKind::Sequence(sequence) = &mut expression.kind {
            stmts_names_mut(&mut sequence.statements, f);
        }
    });
}

fn dependency_name_mut(dependency: &mut IrDependency, f: &mut impl FnMut(&mut String)) {
    match dependency {
        IrDependency::PackedRange { storage, .. } => dependency_name_mut(storage, f),
        IrDependency::Scalar(name) | IrDependency::Real(name) => f(name),
        IrDependency::ArrayElement { .. }
        | IrDependency::ArrayContents(_)
        | IrDependency::ContainerContents(_)
        | IrDependency::ContainerShape(_)
        | IrDependency::Object(_)
        | IrDependency::SharedCell { .. }
        | IrDependency::SharedNative { .. }
        | IrDependency::RefFormal { .. }
        | IrDependency::NativeRefFormal { .. }
        | IrDependency::NativeAccess(_)
        | IrDependency::NativeValue(_) => {}
    }
}

fn dependency_names_mut(dependencies: &mut [IrDependency], f: &mut impl FnMut(&mut String)) {
    for dependency in dependencies {
        dependency_name_mut(dependency, f);
    }
}

fn wait_names_mut(
    specs: &mut [(IrWaitSrc, crate::sim::ir::IrEdge)],
    f: &mut impl FnMut(&mut String),
) {
    for (source, _) in specs.iter_mut() {
        match source {
            IrWaitSrc::Sig(name) | IrWaitSrc::Real(name) => f(name),
            IrWaitSrc::Evaluated { reads, .. } | IrWaitSrc::EvaluatedReal { reads, .. } => {
                dependency_names_mut(reads, f)
            }
            IrWaitSrc::FilteredEvent { .. }
            | IrWaitSrc::Event(_)
            | IrWaitSrc::RefFormal { .. }
            | IrWaitSrc::NativeRefFormal { .. }
            | IrWaitSrc::SharedNative { .. } => {}
        }
    }
}

fn pre_fn_names_mut(pre: &mut IrPreFn, f: &mut impl FnMut(&mut String)) {
    match pre {
        IrPreFn::Branch { body, .. }
        | IrPreFn::CapturedBranch { body, .. }
        | IrPreFn::DeferredAssertion { body, .. } => stmts_names_mut(body, f),
        IrPreFn::DisplayEval { prelude, .. } => stmts_names_mut(prelude, f),
        IrPreFn::MonitorReads { reads, .. } => dependency_names_mut(reads, f),
        IrPreFn::MonEval { .. }
        | IrPreFn::EventAssign { .. }
        | IrPreFn::RealEval { .. }
        | IrPreFn::ForceEval { .. } => {}
    }
}

fn stmts_names_mut(stmts: &mut [IrStmt], f: &mut impl FnMut(&mut String)) {
    for statement in stmts {
        stmt_names_mut(statement, f);
    }
}

fn stmt_names_mut(s: &mut IrStmt, f: &mut impl FnMut(&mut String)) {
    match s {
        IrStmt::Located { statement, .. } => stmt_names_mut(statement, f),
        IrStmt::Block(body)
        | IrStmt::Forever { body }
        | IrStmt::ActivationScope { body, .. }
        | IrStmt::Repeat { body, .. }
        | IrStmt::While { body, .. }
        | IrStmt::WaitEventTriggered { body, .. } => stmts_names_mut(body, f),
        IrStmt::If { then_, els, .. } => {
            stmts_names_mut(then_, f);
            if let Some(els) = els {
                stmts_names_mut(els, f);
            }
        }
        IrStmt::ImmediateAssertion {
            if_true, if_false, ..
        } => {
            for arm in [if_true, if_false].into_iter().flatten() {
                stmts_names_mut(arm, f);
            }
        }
        IrStmt::For {
            init, incr, body, ..
        } => {
            stmts_names_mut(init, f);
            stmts_names_mut(incr, f);
            stmts_names_mut(body, f);
        }
        IrStmt::Case { items, .. } => {
            for item in items {
                stmts_names_mut(&mut item.body, f);
            }
        }
        IrStmt::WaitOrder {
            success, failure, ..
        } => {
            stmts_names_mut(success, f);
            stmts_names_mut(failure, f);
        }
        IrStmt::WaitCond { sens, body, .. } => {
            dependency_names_mut(sens, f);
            stmts_names_mut(body, f);
        }
        IrStmt::WaitAny { sens, .. } => dependency_names_mut(sens, f),
        IrStmt::Force { dependencies, .. } => dependency_names_mut(dependencies, f),
        IrStmt::MonitorSet { reads, .. } => dependency_names_mut(reads, f),
        IrStmt::WaitEvents { specs, .. }
        | IrStmt::ClockingCycleWait { specs, .. }
        | IrStmt::ClockingDrive { specs, .. }
        | IrStmt::NonblockingEventTriggerWhen { specs, .. }
        | IrStmt::NonblockingEventAssignWhen { specs, .. } => wait_names_mut(specs, f),
        IrStmt::FixedValueAssign { .. }
        | IrStmt::System(_)
        | IrStmt::VpiCall { .. }
        | IrStmt::UdpStep { .. }
        | IrStmt::SwitchControl { .. }
        | IrStmt::MemoryAccess(_)
        | IrStmt::Memory { .. }
        | IrStmt::Container(_)
        | IrStmt::StreamAssign { .. }
        | IrStmt::Object(_)
        | IrStmt::InterfaceBind(_)
        | IrStmt::PlusArg(_)
        | IrStmt::RandomSeed { .. }
        | IrStmt::Randomize(_)
        | IrStmt::Coverage(_)
        | IrStmt::RandomStateSet { .. }
        | IrStmt::DeclLocal { .. }
        | IrStmt::SharedLocal { .. }
        | IrStmt::FixedArrayFill { .. }
        | IrStmt::FixedArrayOrder(_)
        | IrStmt::RealArrayOrder(_)
        | IrStmt::Assign { .. }
        | IrStmt::DelayedAssign { .. }
        | IrStmt::InertialAssign { .. }
        | IrStmt::InertialEnable(_)
        | IrStmt::Stochastic(_)
        | IrStmt::DelayedStringAssign { .. }
        | IrStmt::DelayedChandleAssign { .. }
        | IrStmt::DeferredImmediateAssertion { .. }
        | IrStmt::CapturedFork { .. }
        | IrStmt::Display { .. }
        | IrStmt::DisplayTyped { .. }
        | IrStmt::Severity { .. }
        | IrStmt::AssertionControl { .. }
        | IrStmt::FileControl { .. }
        | IrStmt::TimeFormat { .. }
        | IrStmt::WaveLimit(_)
        | IrStmt::WaveFileValue(_)
        | IrStmt::Call(_)
        | IrStmt::Return { .. }
        | IrStmt::Release { .. }
        | IrStmt::DeclString { .. }
        | IrStmt::SharedString { .. }
        | IrStmt::EventAssign { .. }
        | IrStmt::EventCapture { .. }
        | IrStmt::EventTrigger { .. }
        | IrStmt::ClockingEventTrigger { .. }
        | IrStmt::NonblockingEventTrigger { .. }
        | IrStmt::QueueProceduralAssertion { .. }
        | IrStmt::Expect { .. }
        | IrStmt::FixedArrayCopy { .. }
        | IrStmt::FixedArrayDeclare(_)
        | IrStmt::FixedArraySharedDeclare(_)
        | IrStmt::NativeValueDeclare(_)
        | IrStmt::NativeValueSharedDeclare(_)
        | IrStmt::NativeValueCopy { .. }
        | IrStmt::EventDeclare { .. }
        | IrStmt::Delay { .. }
        | IrStmt::ClockingSample { .. }
        | IrStmt::SampledClockTick { .. }
        | IrStmt::AssertionClockPulse { .. }
        | IrStmt::Fork { .. }
        | IrStmt::DisableTarget { .. }
        | IrStmt::DeferredAssertionDisable { .. }
        | IrStmt::WaitFork
        | IrStmt::DisableFork
        | IrStmt::MonitorEnable(_)
        | IrStmt::WaveFile(_)
        | IrStmt::WaveDumpVars(_)
        | IrStmt::WaveOn
        | IrStmt::WaveOff
        | IrStmt::WaveDumpAll
        | IrStmt::WaveFlush
        | IrStmt::WaveIgnored { .. }
        | IrStmt::Finish
        | IrStmt::FinishControl { .. }
        | IrStmt::ProgramExit
        | IrStmt::StopControl { .. }
        | IrStmt::PrintTimescale { .. }
        | IrStmt::SdfAnnotate { .. }
        | IrStmt::Label(_)
        | IrStmt::Goto(_)
        | IrStmt::JumpState(_)
        | IrStmt::Nop
        | IrStmt::ModulePathStamp { .. }
        | IrStmt::SetNetDelay { .. }
        | IrStmt::TimingCheckStep => {}
    }
}
