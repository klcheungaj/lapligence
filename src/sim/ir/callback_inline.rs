//! What a read-only evaluator may inline of a function call.
//!
//! Evaluated event controls, force sources and `$monitor`/`$strobe`
//! arguments run as read-only callbacks, and the expressions of concurrent
//! assertions run in assertion callbacks. Neither may publish a signal write,
//! suspend or allocate native storage, so a function call there is inlined
//! into a private frame (`emit_c::owned::pure_calls`). This module states
//! which calls and bodies qualify; emission and the assertion lowering
//! (IEEE 1800-2009 16.6 diagnostics) both decide through it.
use super::{IrCallArg, IrCallExpr, IrExpr, IrExprKind, IrFunc, IrLhs, IrModel, IrStmt};

/// Why a called function cannot run in a private read-only frame, before its
/// body is looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::sim) enum CallbackBlocker {
    /// A static function whose result storage keeps a value from an earlier
    /// call: the body reads it or does not set it on every path.
    StaticResult,
    /// A static function with static variables, which persist across calls.
    StaticVariables,
    /// Formal `index` is an output, inout or non-const `ref` formal.
    WritableFormal(usize),
    /// Formal `index` has a form the private frame cannot bind (a string,
    /// chandle or event formal, or a container formal of static storage).
    UnsupportedFormal(usize),
    /// A DPI-C import.
    Foreign,
    /// A class method called through an object or a virtual slot.
    ClassMethod,
    /// A string or chandle result.
    NativeResult,
    /// Helper bodies the function declares (`IrFunc::pre_fns`).
    NestedHelpers,
    /// A task or void function.
    NoResult,
}

/// Why a function body cannot run in a private read-only frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::sim) enum CallbackEffect {
    /// A nonblocking assignment.
    Nonblocking,
    /// A blocking assignment to storage outside the frame; `signal` is its
    /// root signal when it has one.
    VisibleWrite { signal: Option<usize> },
    /// An increment, decrement or assignment operator on storage outside the
    /// frame.
    VisibleMutation { signal: Option<usize> },
    /// A conditional pattern that binds a variable.
    PatternBinding,
    /// A statement sequence inside an expression.
    StatementSequence,
    /// A delay, wait or event control.
    ConsumesTime,
    /// A display or severity task.
    Output,
    /// Any other scheduler, allocation or foreign effect.
    Other,
}

impl CallbackEffect {
    /// The emitter's diagnostic text for the effect.
    pub(in crate::sim) fn reason(self) -> &'static str {
        match self {
            Self::Nonblocking => "callback helper uses a nonblocking assignment",
            Self::VisibleWrite { .. } => "callback helper writes visible state",
            Self::VisibleMutation { .. } => "mutation writes visible state",
            Self::PatternBinding => "conditional pattern binding",
            Self::StatementSequence => "statement sequence",
            Self::ConsumesTime => "callback helper consumes simulation time",
            Self::Output | Self::Other => {
                "callback helper has scheduler, allocation or foreign effects"
            }
        }
    }
}

/// The first reason `call` cannot be inlined into a private frame, in the
/// order the emitter reports them; `None` when only its body remains to be
/// checked ([`callback_safe_statements`] on [`callback_body`]).
pub(in crate::sim) fn callback_call_blocker(
    model: &IrModel,
    call: &IrCallExpr,
) -> Option<CallbackBlocker> {
    let function = &model.funcs[call.f];
    if !function.automatic && function.ret.is_some() && !function.callback_return_independent {
        return Some(CallbackBlocker::StaticResult);
    }
    // Static functions normally retain return/formal storage, but a function
    // with no static locals and a lowering-proven independent result can be
    // materialized privately. Static locals are never hidden by the frame.
    if !function.automatic && !function.locals.is_empty() {
        return Some(CallbackBlocker::StaticVariables);
    }
    if function.dpi.is_some() {
        return Some(CallbackBlocker::Foreign);
    }
    if function.receiver_class.is_some()
        || function.virtual_slot.is_some()
        || call.receiver.is_some()
        || call.virtual_call.is_some()
        || call.virtual_dispatch
    {
        return Some(CallbackBlocker::ClassMethod);
    }
    if function.ret_string || function.ret_chandle {
        return Some(CallbackBlocker::NativeResult);
    }
    if !function.pre_fns.is_empty() {
        return Some(CallbackBlocker::NestedHelpers);
    }
    for (index, formal) in function.formals.iter().enumerate() {
        if formal.is_address() && !(formal.is_ref() && formal.const_ref) {
            return Some(CallbackBlocker::WritableFormal(index));
        }
        // An input container formal with activation storage can name the
        // actual. Static functions keep formal storage in the model, and a
        // reader of that storage would not see the alias.
        let container = formal.container.is_none()
            || formal.is_ref()
            || (formal.mode == super::IrFormalMode::Input
                && formal
                    .container
                    .and_then(|container| model.containers.get(container))
                    .is_some_and(|container| container.activation));
        if !container || formal.string || formal.chandle || formal.event {
            return Some(CallbackBlocker::UnsupportedFormal(index));
        }
    }
    if function.ret.is_none() {
        return Some(CallbackBlocker::NoResult);
    }
    None
}

/// The body a private frame runs: static functions lower by-value input
/// formals as a leading copy into persistent model storage, which the frame
/// replaces by its own private copy of every input, so the compiler-marked
/// prologue assignments are dropped.
pub(in crate::sim) fn callback_body(function: &IrFunc) -> Vec<IrStmt> {
    function
        .body
        .iter()
        .filter(|statement| {
            !is_callback_formal_copy(statement, &function.callback_private_formal_copies)
        })
        .cloned()
        .collect()
}

fn is_callback_formal_copy(statement: &IrStmt, copies: &[(usize, usize)]) -> bool {
    matches!(
        statement,
        IrStmt::Assign {
            lhs: IrLhs::Whole(signal),
            rhs,
            nba: false,
        } if matches!(rhs.kind(), IrExprKind::FormalRead(index)
            if copies.contains(&(*signal, *index)))
    )
}

/// Statement forms that can appear in a zero-time function whose only effects
/// are private locals and structured control flow. Qualified branches are
/// retained: their runtime diagnostic is part of the function's observable
/// behavior even though the selected body remains private to the callback.
/// `result` is the function's result signal, which the frame replaces by its
/// private result cell.
pub(in crate::sim) fn callback_safe_statements(
    body: &[IrStmt],
    result: Option<usize>,
) -> Result<(), CallbackEffect> {
    for statement in body {
        match statement.unlocated() {
            IrStmt::Nop | IrStmt::Label(_) | IrStmt::Goto(_) => {}
            // A statement coverage hit only counts in model storage.
            statement if statement.is_statement_hit() => {}
            IrStmt::Block(body) => callback_safe_statements(body, result)?,
            IrStmt::DeclLocal { init, .. } | IrStmt::SharedLocal { init, .. } => {
                if let Some(init) = init {
                    callback_safe_expression(init, result)?;
                }
            }
            IrStmt::Assign { lhs, rhs, nba } => {
                if *nba {
                    return Err(CallbackEffect::Nonblocking);
                }
                if !private_callback_target(lhs, result) {
                    return Err(CallbackEffect::VisibleWrite {
                        signal: lhs_signal(lhs),
                    });
                }
                let mut failure = None;
                lhs.expressions(&mut |value| {
                    if let Err(error) = callback_safe_expression(value, result) {
                        failure = Some(error);
                    }
                });
                if let Some(error) = failure {
                    return Err(error);
                }
                callback_safe_expression(rhs, result)?;
            }
            IrStmt::If {
                cond,
                then_,
                els,
                check: _,
            } => {
                callback_safe_expression(cond, result)?;
                callback_safe_statements(then_, result)?;
                if let Some(els) = els {
                    callback_safe_statements(els, result)?;
                }
            }
            IrStmt::While { cond, body } => {
                callback_safe_expression(cond, result)?;
                callback_safe_statements(body, result)?;
            }
            IrStmt::Repeat { count, body } => {
                callback_safe_expression(count, result)?;
                callback_safe_statements(body, result)?;
            }
            IrStmt::For {
                init,
                cond,
                incr,
                body,
            } => {
                callback_safe_statements(init, result)?;
                callback_safe_expression(cond, result)?;
                callback_safe_statements(incr, result)?;
                callback_safe_statements(body, result)?;
            }
            IrStmt::Forever { body } => callback_safe_statements(body, result)?,
            IrStmt::Case { sel, items, .. } => {
                callback_safe_expression(sel, result)?;
                for item in items {
                    callback_safe_statements(&item.body, result)?;
                }
            }
            IrStmt::Return { value } => {
                if let Some(value) = value {
                    callback_safe_expression(value, result)?;
                }
            }
            other => return Err(statement_effect(other)),
        }
    }
    Ok(())
}

/// Whether a write goes to private storage: a local, or the function's
/// result variable when it is signal `result`, which the callback replaces by
/// its private result cell.
pub(in crate::sim) fn private_callback_target(lhs: &IrLhs, result: Option<usize>) -> bool {
    match lhs {
        IrLhs::WholeRef { .. } => true,
        IrLhs::Whole(signal)
        | IrLhs::Bit(signal, ..)
        | IrLhs::Part(signal, ..)
        | IrLhs::IdxPart(signal, ..) => result == Some(*signal),
        IrLhs::PackedSelect { target, .. } => private_callback_target(target, result),
        IrLhs::Stream { parts, .. } => {
            !parts.is_empty()
                && parts
                    .iter()
                    .all(|(part, _)| private_callback_target(part, result))
        }
        _ => false,
    }
}

/// The signal a write lands in, for diagnostics.
pub(in crate::sim) fn lhs_signal(lhs: &IrLhs) -> Option<usize> {
    match lhs {
        IrLhs::Whole(signal)
        | IrLhs::Bit(signal, ..)
        | IrLhs::Part(signal, ..)
        | IrLhs::IdxPart(signal, ..) => Some(*signal),
        IrLhs::PackedSelect { target, .. } => lhs_signal(target),
        IrLhs::Stream { parts, .. } => parts.iter().find_map(|(part, _)| lhs_signal(part)),
        _ => None,
    }
}

fn callback_safe_expression(expr: &IrExpr, result: Option<usize>) -> Result<(), CallbackEffect> {
    match &expr.kind {
        IrExprKind::Mutation(mutation) => {
            if !private_callback_target(&mutation.lhs, result) {
                return Err(CallbackEffect::VisibleMutation {
                    signal: lhs_signal(&mutation.lhs),
                });
            }
            let mut failure = None;
            mutation.lhs.expressions(&mut |value| {
                if let Err(error) = callback_safe_expression(value, result) {
                    failure = Some(error);
                }
            });
            if let Some(error) = failure {
                return Err(error);
            }
            callback_safe_expression(&mutation.value, result)
        }
        IrExprKind::Pattern(_) => Err(CallbackEffect::PatternBinding),
        IrExprKind::Sequence(sequence) if !sequence.binds_views_only() => {
            Err(CallbackEffect::StatementSequence)
        }
        _ => Ok(()),
    }
}

fn statement_effect(statement: &IrStmt) -> CallbackEffect {
    match statement {
        IrStmt::Delay { .. }
        | IrStmt::ClockingCycleWait { .. }
        | IrStmt::WaitEvents { .. }
        | IrStmt::WaitAny { .. }
        | IrStmt::WaitCond { .. }
        | IrStmt::WaitFork
        | IrStmt::WaitOrder { .. }
        | IrStmt::WaitEventTriggered { .. } => CallbackEffect::ConsumesTime,
        IrStmt::Display { .. } | IrStmt::DisplayTyped { .. } | IrStmt::Severity { .. } => {
            CallbackEffect::Output
        }
        _ => CallbackEffect::Other,
    }
}

/// The by-value expressions of `call`'s actuals that a private frame
/// evaluates in the caller (an input's value and the read of a `const ref`
/// actual), or `None` when an actual has no such form. Actuals are in C
/// parameter order: address formals first, then by-value inputs.
pub(in crate::sim) fn callback_argument_values<'c>(
    model: &IrModel,
    call: &'c IrCallExpr,
) -> Option<Vec<&'c IrExpr>> {
    let formals = &model.funcs[call.f].formals;
    if formals.len() != call.args.len() {
        return None;
    }
    let addresses = formals.iter().filter(|formal| formal.is_address());
    let inputs = formals.iter().filter(|formal| !formal.is_address());
    addresses
        .chain(inputs)
        .zip(&call.args)
        .map(|(formal, argument)| match argument {
            IrCallArg::Val(expression) => Some(expression),
            IrCallArg::RefAddr { read, .. } if formal.const_ref => Some(read.as_ref()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::ir::{IrDepth, IrFormal, IrFormalMode, IrType};

    fn byte() -> IrType {
        IrType::Packed {
            width: 8,
            signed: false,
            two_state: false,
        }
    }

    fn read(signal: usize) -> IrExpr {
        IrExpr::new(IrExprKind::SigRead(signal), 8, false, None)
    }

    fn model_with(formals: Vec<IrFormal>, body: Vec<IrStmt>) -> IrModel {
        let mut model = IrModel::new("callback_inline".to_owned(), 1).unwrap();
        model.funcs.push(IrFunc::new(
            "f".to_owned(),
            Some(byte()),
            formals,
            Vec::new(),
            Vec::new(),
            body,
        ));
        model
    }

    #[test]
    fn writable_formals_block_and_const_ref_actuals_are_read_in_place() {
        let mut output = IrFormal::new(true, 8, false).unwrap();
        output.mode = IrFormalMode::Output;
        let model = model_with(vec![output], Vec::new());
        let call = IrCallExpr::new(0, vec![IrCallArg::Val(read(0))], IrDepth::PROC, false);
        assert_eq!(
            callback_call_blocker(&model, &call),
            Some(CallbackBlocker::WritableFormal(0))
        );

        // A `const ref` formal comes first in C parameter order and passes
        // the read of its actual; the input follows.
        let mut const_ref = IrFormal::new(false, 8, false).unwrap();
        const_ref.mode = IrFormalMode::Ref;
        const_ref.const_ref = true;
        let input = IrFormal::new(false, 8, false).unwrap();
        let model = model_with(vec![input, const_ref], Vec::new());
        let reference = IrCallArg::RefAddr {
            addr: "&s1".to_owned(),
            width: 8,
            signed: false,
            two_state: false,
            const_ref: false,
            lhs: Box::new(IrLhs::Whole(1)),
            read: Box::new(read(1)),
            stop_unselected: None,
        };
        let call = IrCallExpr::new(
            0,
            vec![reference, IrCallArg::Val(read(0))],
            IrDepth::PROC,
            false,
        );
        assert_eq!(callback_call_blocker(&model, &call), None);
        let values = callback_argument_values(&model, &call).expect("by-value actuals");
        assert_eq!(values, vec![&read(1), &read(0)]);
    }

    #[test]
    fn body_effects_name_the_written_signal() {
        let write = IrStmt::Assign {
            lhs: IrLhs::Whole(3),
            rhs: read(0),
            nba: false,
        };
        assert_eq!(
            callback_safe_statements(std::slice::from_ref(&write), None),
            Err(CallbackEffect::VisibleWrite { signal: Some(3) })
        );
        // The result signal is the frame's private result cell.
        assert_eq!(callback_safe_statements(&[write], Some(3)), Ok(()));
        let nonblocking = IrStmt::Assign {
            lhs: IrLhs::Whole(3),
            rhs: read(0),
            nba: true,
        };
        assert_eq!(
            callback_safe_statements(&[nonblocking], Some(3)),
            Err(CallbackEffect::Nonblocking)
        );
    }
}
