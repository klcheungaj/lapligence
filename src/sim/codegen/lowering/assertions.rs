//! Concurrent assertion lowering.
//!
//! The H22 sequence lowerer uses one shared sampled-clock automaton for
//! concatenation, repetition, and the admitted sequence combinators. H23 adds
//! bounded one-cycle property composition and recursive use of owned named
//! sequence/property bodies; H24 adds per-attempt local storage, local input
//! formal capture, and ordered match-item effects. Forms outside the
//! executable subset fail closed here rather than becoming an untimed
//! immediate assertion.

use std::collections::HashSet;

use super::assertion_context::PropertyLocalInit;
use super::*;

mod calls;
mod clocks;
mod endpoints;
mod future;
mod locals;
mod match_calls;
pub(super) use locals::local_assignment;
mod procedural;
pub(in crate::sim::codegen) use procedural::{ProcedureClock, QueuedValue};
mod property;
use crate::core::db::{
    AssertionBinaryOp, AssertionExprKind, AssertionRange, AssertionRepetition,
    AssertionRepetitionKind, AssertionUnaryOp, ConcurrentAssertionKind, EventSpec,
};
use crate::sim::ir::{
    IrAssertion, IrBinOp, IrConcurrentAssertionKind, IrExpr, IrExprKind, IrLhs, IrProcess,
    IrSampledClock, IrSampledClockKind, IrSampledDomain, IrSequence, IrSequenceJoin,
    IrSequenceJoinKind, IrSequenceLocal, IrSequenceRange, IrSequenceTransition, IrShape, IrUnOp,
};

/// Upper bound on automaton states for one lowered sequence graph. Literal
/// repetition bounds (`s[*1000]`) unroll their body once per iteration;
/// unbounded forms never unroll beyond their lower bound. Exceeding the
/// budget is an explicit lowering error rather than an unbounded C table.
const SEQUENCE_STATE_BUDGET: u32 = 1 << 20;

struct PropertyParts {
    clock_signal: usize,
    posedge: bool,
    /// `iff` condition of the leading clocking event.
    clock_gate: Option<NodeId>,
    disable_signal: Option<usize>,
    antecedent: Option<IrExpr>,
    consequent: Option<IrExpr>,
    antecedent_sequence: Option<IrSequence>,
    consequent_sequence: Option<IrSequence>,
    overlapped: bool,
    abort_condition: Option<IrExpr>,
    abort_reject: bool,
    abort_sync: bool,
}

struct SequenceBuilder {
    next_state: u32,
    next_scope: u32,
    transitions: Vec<IrSequenceTransition>,
    atoms: Vec<IrExpr>,
    first_match: bool,
    first_match_states: Vec<u32>,
    match_items: Vec<IrExpr>,
    joins: Vec<IrSequenceJoin>,
}

#[derive(Clone, Copy)]
struct SequenceFragment {
    /// Empty-word alternative, separate from the nonempty NFA paths.
    empty: bool,
    start: u32,
    accept: u32,
    leading_clock: Option<SampledClock>,
    trailing_clock: Option<SampledClock>,
}

impl SequenceBuilder {
    fn new() -> Self {
        Self {
            next_state: 0,
            next_scope: 1,
            transitions: Vec::new(),
            atoms: Vec::new(),
            first_match: false,
            first_match_states: Vec::new(),
            match_items: Vec::new(),
            joins: Vec::new(),
        }
    }

    fn state(&mut self) -> Result<u32, String> {
        let state = self.next_state;
        if state >= SEQUENCE_STATE_BUDGET {
            return Err(format!(
                "sequence automaton exceeds the {SEQUENCE_STATE_BUDGET}-state lowering budget"
            ));
        }
        self.next_state = self
            .next_state
            .checked_add(1)
            .ok_or_else(|| "sequence automaton has too many states".to_owned())?;
        Ok(state)
    }

    fn edge_with_clock(
        &mut self,
        from: u32,
        to: u32,
        delay: AssertionRange,
        atom: Option<IrExpr>,
        clock: Option<SampledClock>,
    ) -> Result<(), String> {
        let atom = atom
            .map(|expr| {
                let index = self.atoms.len();
                self.atoms.push(expr);
                u32::try_from(index)
                    .map_err(|_| "sequence has too many atom expressions".to_owned())
            })
            .transpose()?;
        self.transitions.push(IrSequenceTransition {
            from,
            to,
            delay: IrSequenceRange {
                min: delay.min,
                max: delay.max,
            },
            clock_signal: clock.map(|clock| clock.signal),
            clock_posedge: clock.is_some_and(|clock| clock.posedge),
            atom,
            match_start: None,
            match_count: 0,
            enter_scope: None,
            exit_scope: None,
            enter_join: None,
            exit_join: None,
        });
        Ok(())
    }

    fn epsilon_with_clock(
        &mut self,
        from: u32,
        to: u32,
        delay: AssertionRange,
        clock: Option<SampledClock>,
    ) -> Result<(), String> {
        self.edge_with_clock(from, to, delay, None, clock)
    }

    /// Attach source-order match items to every path entering a fragment's
    /// endpoint. The fragment has just been lowered, so no enclosing
    /// concatenation edge has been emitted yet; this keeps each side effect at
    /// the sequence point where its match item is prescribed.
    fn attach_match_items(&mut self, endpoint: u32, items: Vec<IrExpr>) -> Result<(), String> {
        if items.is_empty() {
            return Ok(());
        }
        let start = u32::try_from(self.match_items.len())
            .map_err(|_| "sequence has too many match-item expressions".to_owned())?;
        let count = u32::try_from(items.len())
            .map_err(|_| "sequence has too many match-item expressions".to_owned())?;
        let mut attached = false;
        for transition in &mut self.transitions {
            if transition.to != endpoint {
                continue;
            }
            attached = true;
            if transition.match_count == 0 {
                transition.match_start = Some(start);
                transition.match_count = count;
                continue;
            }
            let existing_start = transition
                .match_start
                .ok_or_else(|| "sequence transition has an invalid match-item range".to_owned())?;
            let existing_end = existing_start
                .checked_add(transition.match_count)
                .ok_or_else(|| "sequence match-item range overflows".to_owned())?;
            if existing_end != start {
                return Err(
                    "nested sequence match items do not have a contiguous source-order range"
                        .to_owned(),
                );
            }
            transition.match_count = transition
                .match_count
                .checked_add(count)
                .ok_or_else(|| "sequence match-item range overflows".to_owned())?;
        }
        if !attached {
            return Err("sequence match item has no reachable endpoint".to_owned());
        }
        self.match_items.extend(items);
        Ok(())
    }

    fn finish(
        self,
        fragment: SequenceFragment,
        locals: Vec<IrSequenceLocal>,
        initializers: Vec<IrExpr>,
        initializer_slots: Vec<u32>,
    ) -> Result<IrSequence, String> {
        IrSequence::new(
            self.next_state,
            fragment.start,
            fragment.accept,
            self.transitions,
            self.atoms,
            self.first_match,
            self.first_match_states,
            locals,
            self.match_items,
            initializers,
            initializer_slots,
            fragment.empty,
            self.joins,
            fragment.leading_clock.map(|clock| clock.signal),
            fragment.leading_clock.is_some_and(|clock| clock.posedge),
            fragment.trailing_clock.map(|clock| clock.signal),
            fragment.trailing_clock.is_some_and(|clock| clock.posedge),
        )
        .map_err(|error| error.to_string())
    }

    fn concatenate(
        &mut self,
        left: SequenceFragment,
        right: SequenceFragment,
        delay: AssertionRange,
    ) -> Result<SequenceFragment, String> {
        let start = self.state()?;
        let accept = self.state()?;
        let clock = right.leading_clock.or(left.trailing_clock);
        if let (Some(a), Some(b)) = (left.trailing_clock, right.leading_clock) {
            if a.signal != b.signal || a.posedge != b.posedge {
                if !matches!((delay.min, delay.max), (0, Some(0)) | (1, Some(1))) {
                    return Err(
                        "cross-clock sequence boundaries require an exact ##0 or ##1".to_owned(),
                    );
                }
                if left.empty || right.empty {
                    return Err(
                        "multiclock sequence segments must not admit empty matches".to_owned()
                    );
                }
            }
        }
        self.epsilon_with_clock(start, left.start, zero_range(), left.leading_clock)?;
        self.epsilon_with_clock(left.accept, right.start, delay.clone(), clock)?;
        self.epsilon_with_clock(right.accept, accept, zero_range(), right.trailing_clock)?;
        // Empty endpoints lie before the starting tick. Normalize them before
        // emission, so no runtime token must travel backwards in sampled time.
        if delay.max.is_none_or(|max| max >= 1) {
            let reduced = AssertionRange {
                min: delay.min.max(1) - 1,
                max: delay.max.map(|max| max - 1),
            };
            if left.empty {
                self.epsilon_with_clock(start, right.start, reduced.clone(), clock)?;
            }
            if right.empty {
                self.epsilon_with_clock(left.accept, accept, reduced, left.trailing_clock)?;
            }
        }
        if left.empty && right.empty && delay.max.is_none_or(|max| max >= 2) {
            self.epsilon_with_clock(
                start,
                accept,
                AssertionRange {
                    min: delay.min.max(2) - 2,
                    max: delay.max.map(|max| max - 2),
                },
                clock,
            )?;
        }
        Ok(SequenceFragment {
            empty: left.empty
                && right.empty
                && delay.min <= 1
                && delay.max.is_none_or(|max| max >= 1),
            start,
            accept,
            leading_clock: left.leading_clock.or(right.leading_clock),
            trailing_clock: right.trailing_clock.or(left.trailing_clock),
        })
    }

    fn first_match(&mut self, inner: SequenceFragment) -> Result<SequenceFragment, String> {
        let start = self.state()?;
        let accept = self.state()?;
        if !inner.empty {
            let scope = self.next_scope;
            self.next_scope = scope
                .checked_add(1)
                .ok_or_else(|| "too many first_match scopes".to_owned())?;
            self.epsilon_with_clock(start, inner.start, zero_range(), inner.leading_clock)?;
            self.transitions.last_mut().unwrap().enter_scope = Some(scope);
            self.epsilon_with_clock(inner.accept, accept, zero_range(), inner.trailing_clock)?;
            self.transitions.last_mut().unwrap().exit_scope = Some(scope);
        }
        // An admitted empty alternative is always the earliest endpoint.
        Ok(SequenceFragment {
            empty: inner.empty,
            start,
            accept,
            leading_clock: inner.leading_clock,
            trailing_clock: inner.trailing_clock,
        })
    }

    /// Join two operands that start on the same tick. The runtime forks one
    /// thread per operand at the enter edge and pairs operand endpoints at
    /// the exit edges by `kind`; operand empty words are part of the plan so
    /// `and` can treat them as already matched.
    fn join(
        &mut self,
        kind: IrSequenceJoinKind,
        left: SequenceFragment,
        right: SequenceFragment,
    ) -> Result<SequenceFragment, String> {
        let clocks_differ = |a: Option<SampledClock>, b: Option<SampledClock>| matches!((a, b), (Some(a), Some(b)) if a.signal != b.signal || a.posedge != b.posedge);
        if clocks_differ(left.leading_clock, right.leading_clock)
            || clocks_differ(left.trailing_clock, right.trailing_clock)
            || clocks_differ(left.leading_clock, left.trailing_clock)
            || clocks_differ(right.leading_clock, right.trailing_clock)
        {
            return Err(
                "and/intersect/within/throughout operands must share one clock; multiclocked \
                 operands are not supported"
                    .to_owned(),
            );
        }
        let index = u32::try_from(self.joins.len())
            .map_err(|_| "sequence has too many joins".to_owned())?;
        let start = self.state()?;
        let accept = self.state()?;
        self.joins.push(IrSequenceJoin {
            kind,
            left_start: left.start,
            right_start: right.start,
            left_empty: left.empty,
            right_empty: right.empty,
        });
        self.epsilon_with_clock(start, left.start, zero_range(), left.leading_clock)?;
        self.transitions.last_mut().unwrap().enter_join = Some(index);
        self.epsilon_with_clock(left.accept, accept, zero_range(), left.trailing_clock)?;
        self.transitions.last_mut().unwrap().exit_join = Some(index);
        self.epsilon_with_clock(right.accept, accept, zero_range(), right.trailing_clock)?;
        self.transitions.last_mut().unwrap().exit_join = Some(index);
        Ok(SequenceFragment {
            empty: left.empty && right.empty,
            start,
            accept,
            leading_clock: left.leading_clock.or(right.leading_clock),
            trailing_clock: left.trailing_clock.or(right.trailing_clock),
        })
    }
}

fn unbounded_star() -> AssertionRepetition {
    AssertionRepetition {
        kind: AssertionRepetitionKind::Consecutive,
        range: AssertionRange { min: 0, max: None },
    }
}

/// The constant `1'b1` sequence atom used by the `within` padding.
fn true_atom() -> IrExpr {
    IrExpr::new(
        IrExprKind::Const(crate::sim::ir::IrConst {
            bits: vec![1],
            x: vec![0],
            z: vec![0],
            width: 1,
            signed: false,
            real: None,
            fill: None,
        }),
        1,
        false,
        None,
    )
}

fn zero_range() -> AssertionRange {
    AssertionRange {
        min: 0,
        max: Some(0),
    }
}

#[allow(clippy::too_many_arguments)]
fn repetition_step(
    builder: &mut SequenceBuilder,
    from: u32,
    to: u32,
    delay: AssertionRange,
    atom: &IrExpr,
    negative: &IrExpr,
    kind: AssertionRepetitionKind,
    clock: Option<SampledClock>,
) -> Result<(), String> {
    builder.edge_with_clock(from, to, delay.clone(), Some(atom.clone()), clock)?;
    if kind != AssertionRepetitionKind::Consecutive {
        let waiting = builder.state()?;
        let unit = AssertionRange {
            min: 1,
            max: Some(1),
        };
        builder.edge_with_clock(from, waiting, delay, Some(negative.clone()), clock)?;
        builder.edge_with_clock(
            waiting,
            waiting,
            unit.clone(),
            Some(negative.clone()),
            clock,
        )?;
        builder.edge_with_clock(waiting, to, unit, Some(atom.clone()), clock)?;
    }
    Ok(())
}

fn repetition_accept(
    builder: &mut SequenceBuilder,
    from: u32,
    accept: u32,
    negative: &IrExpr,
    kind: AssertionRepetitionKind,
    clock: Option<SampledClock>,
) -> Result<(), String> {
    builder.epsilon_with_clock(from, accept, zero_range(), clock)?;
    if kind == AssertionRepetitionKind::Nonconsecutive {
        let tail = builder.state()?;
        let unit = AssertionRange {
            min: 1,
            max: Some(1),
        };
        builder.edge_with_clock(from, tail, unit.clone(), Some(negative.clone()), clock)?;
        builder.edge_with_clock(tail, tail, unit, Some(negative.clone()), clock)?;
        builder.epsilon_with_clock(tail, accept, zero_range(), clock)?;
    }
    Ok(())
}

impl Codegen<'_> {
    pub(super) fn emit_concurrent_assertion(
        &mut self,
        inst: NodeId,
        path: &str,
        assertion: NodeId,
    ) -> Result<(), String> {
        self.emit_concurrent_assertion_unlocated(inst, path, assertion)
            .map_err(|error| self.locate_error(assertion, error))
    }

    /// [`Self::emit_concurrent_assertion`] before its failure is located.
    fn emit_concurrent_assertion_unlocated(
        &mut self,
        inst: NodeId,
        path: &str,
        assertion: NodeId,
    ) -> Result<(), String> {
        // `restrict property` "is not verified in simulation" (IEEE
        // 1800-2009 16.15.4): it creates no assertion.
        if matches!(
            self.kind(assertion),
            NodeKind::Stmt(StmtKind::ConcurrentAssertion {
                kind: ConcurrentAssertionKind::Restrict,
                ..
            })
        ) {
            return Ok(());
        }
        // The frontend wraps a labeled assertion in a named block (SV 16.15
        // names it by label), which the suffix includes; an unlabeled
        // assertion reports its enclosing scope, the LRM leaving the
        // tool-assigned name unspecified.
        let display = format!(
            "{}{}",
            self.display_path(path),
            self.named_scope_suffix(path, assertion)
        );
        let previous = self.assertion_display_scope.replace(display);
        // Property operands are sampled by the assertion itself; only its
        // action blocks read checker formals as procedural code.
        let previous_sampling = std::mem::replace(&mut self.checker_sampling, false);
        let result = self.emit_concurrent_assertion_scoped(inst, path, assertion);
        self.checker_sampling = previous_sampling;
        self.assertion_display_scope = previous;
        result
    }

    fn emit_concurrent_assertion_scoped(
        &mut self,
        inst: NodeId,
        path: &str,
        assertion: NodeId,
    ) -> Result<(), String> {
        self.inst = inst;
        let NodeKind::Stmt(StmtKind::ConcurrentAssertion { property, .. }) = self.kind(assertion)
        else {
            return Err(format!(
                "node is not a concurrent assertion: {:?}",
                self.kind(assertion)
            ));
        };
        let property = *property;
        let default_disable = match self.kind(assertion) {
            NodeKind::Stmt(StmtKind::ConcurrentAssertion {
                default_disable, ..
            }) => *default_disable,
            _ => None,
        };
        let previous_origin = self.assertion_inferred_origin.replace(assertion);
        let previous_disable = self.assertion_default_disable.replace(default_disable);
        let result = self.emit_concurrent_assertion_resolved(inst, path, assertion, property);
        self.assertion_inferred_origin = previous_origin;
        self.assertion_default_disable = previous_disable;
        result
    }

    fn emit_concurrent_assertion_resolved(
        &mut self,
        inst: NodeId,
        path: &str,
        assertion: NodeId,
        property: NodeId,
    ) -> Result<(), String> {
        // Multiclocking decides the lowering path, so it is known first.
        let clocks = self.resolve_assertion_clocks(path, property, None, assertion)?;
        let changes = self.collect_clock_changes(
            path,
            property,
            Some(clocks.context.unwrap_or(clocks.leading)),
        )?;
        let previous = std::mem::replace(&mut self.assertion_clock_changes, changes);
        let result = self.emit_concurrent_assertion_clocked(inst, path, assertion);
        self.assertion_clock_changes = previous;
        result
    }

    /// `$inferred_disable` (IEEE 1800-2009 16.15.7) as a `disable iff`
    /// condition: the default disable condition at the assertion statement,
    /// or `None` for 1'b0 when no default disable declaration applies.
    pub(super) fn inferred_disable(&self, condition: NodeId) -> Option<Option<NodeId>> {
        if !matches!(self.kind(condition), NodeKind::SysCall { name } if name == "$inferred_disable")
        {
            return None;
        }
        // A checker formal default stands for the condition where the
        // checker is instantiated (17.4), not where it is declared.
        if let Some(actual) = self.db.checker_actual(condition) {
            return Some(
                self.db
                    .checker_instance(actual.instance)
                    .and_then(|checker| checker.default_disable),
            );
        }
        Some(self.assertion_default_disable.flatten())
    }

    fn emit_concurrent_assertion_clocked(
        &mut self,
        inst: NodeId,
        path: &str,
        assertion: NodeId,
    ) -> Result<(), String> {
        let (kind, property, label, default_disable) = match self.kind(assertion) {
            NodeKind::Stmt(StmtKind::ConcurrentAssertion {
                kind,
                property,
                label,
                default_disable,
                ..
            }) => (*kind, *property, label.clone(), *default_disable),
            other => return Err(format!("node is not a concurrent assertion: {other:?}")),
        };
        let location = self.source_location(assertion);
        // Control-task selectors name the assertion through the named blocks
        // and subroutines around a procedural assertion (SV 20.11).
        let scope = format!("{path}{}", self.named_scope_suffix(path, assertion));
        let ir_kind = match kind {
            ConcurrentAssertionKind::Assert => IrConcurrentAssertionKind::Assert,
            ConcurrentAssertionKind::Assume => IrConcurrentAssertionKind::Assume,
            ConcurrentAssertionKind::Cover => IrConcurrentAssertionKind::Cover,
            ConcurrentAssertionKind::CoverSequence => IrConcurrentAssertionKind::CoverSequence,
            ConcurrentAssertionKind::Expect => IrConcurrentAssertionKind::Expect,
            ConcurrentAssertionKind::Restrict => {
                return Err(crate::sim::codegen::error::located(
                    &location,
                    "`restrict property` is not simulated (IEEE 1800-2009 16.15.4)",
                ))
            }
        };
        // An instance that saved values when it was queued (16.15.6.1) keeps
        // them with its attempt, which only the property engine carries.
        if self.property_requires_engine(property) || !self.queued_values.is_empty() {
            let strong_default = matches!(
                kind,
                ConcurrentAssertionKind::Cover
                    | ConcurrentAssertionKind::CoverSequence
                    | ConcurrentAssertionKind::Expect
            );
            let mut program =
                self.lower_property_program(path, property, assertion, strong_default)?;
            // 16.16 a)-b): an explicit `disable iff` wins over the default.
            if let (None, Some(condition)) = (program.disable, default_disable) {
                program.disable = Some(self.lower_disable_condition(path, condition)?);
            }
            let (pass_action, fail_action) =
                self.lower_assertion_actions(inst, path, assertion, kind, program.clock)?;
            let mut lowered = IrAssertion::new_property(
                assertion.index() as u64,
                scope.clone(),
                label,
                location,
                ir_kind,
                program.clock.signal,
                program.clock.posedge,
                program.disable,
                program.property,
                pass_action,
                fail_action,
            );
            if program.clock.gate.is_some() {
                let gate =
                    self.intern_sampled_clock(path, SampledClockSource::Edge(program.clock), None)?;
                lowered = lowered.with_clock_gate(gate);
            }
            let lowered = self.finish_future_assertion(path, lowered)?;
            self.model.assertions.push(lowered);
            return Ok(());
        }
        let mut parts = self.lower_property(path, property, assertion)?;
        // 16.16 a)-b): an explicit `disable iff` wins over the default.
        if let (None, Some(condition)) = (parts.disable_signal, default_disable) {
            parts.disable_signal = Some(self.lower_disable_condition(path, condition)?);
        }
        let sampled_clock = SampledClock {
            signal: parts.clock_signal,
            posedge: parts.posedge,
            gate: parts.clock_gate,
        };
        let (pass_action, fail_action) =
            self.lower_assertion_actions(inst, path, assertion, kind, sampled_clock)?;
        let kind = ir_kind;
        let abort_condition = parts.abort_condition.clone();
        let abort_reject = parts.abort_reject;
        let abort_sync = parts.abort_sync;
        // `@(posedge clk iff en)`, written or inherited from default clocking
        // (16.17 a)), is a clocking event that occurs only when `en` is true
        // as the edge happens (9.4.2.3); the runtime reads the interned gate
        // at the clock write.
        let clock_gate = match parts.clock_gate {
            Some(_) => Some(self.intern_sampled_clock(
                path,
                SampledClockSource::Edge(sampled_clock),
                None,
            )?),
            None => None,
        };
        let gated = |assertion: IrAssertion| match clock_gate {
            Some(clock) => assertion.with_clock_gate(clock),
            None => assertion,
        };
        if let Some(consequent) = parts.consequent {
            let assertion = IrAssertion::new(
                assertion.index() as u64,
                scope.clone(),
                label,
                location,
                kind,
                parts.clock_signal,
                parts.posedge,
                parts.disable_signal,
                parts.antecedent,
                consequent,
                parts.overlapped,
                pass_action,
                fail_action,
            );
            let assertion = self.finish_future_assertion(
                path,
                gated(match abort_condition {
                    Some(condition) => {
                        assertion.with_abort_control(condition, abort_reject, abort_sync)
                    }
                    None => assertion,
                }),
            )?;
            self.model.assertions.push(assertion);
        } else if let Some(consequent) = parts.consequent_sequence {
            let assertion = IrAssertion::new_sequence(
                assertion.index() as u64,
                scope.clone(),
                label,
                location,
                kind,
                parts.clock_signal,
                parts.posedge,
                parts.disable_signal,
                parts.antecedent_sequence,
                consequent,
                parts.overlapped,
                pass_action,
                fail_action,
            );
            let assertion = self.finish_future_assertion(
                path,
                gated(match abort_condition {
                    Some(condition) => {
                        assertion.with_abort_control(condition, abort_reject, abort_sync)
                    }
                    None => assertion,
                }),
            )?;
            self.model.assertions.push(assertion);
        } else {
            return Err(format!(
                "concurrent assertion has no lowered consequent at {path}"
            ));
        }
        // The assertion registration is shared with ordinary concurrent
        // assertions. The enclosing statement lowerer emits the procedural
        // arm/wait marker for `expect` after this model entry is complete.
        Ok(())
    }

    fn lower_property(
        &mut self,
        path: &str,
        root: NodeId,
        origin: NodeId,
    ) -> Result<PropertyParts, String> {
        self.lower_property_inner(path, root, None, None, origin)
    }

    /// Source position of a sequence node. Composite sequence nodes carry
    /// none, so this descends to the leftmost operand that does, which is
    /// where the composite starts.
    fn leading_location(&self, node: NodeId) -> String {
        let mut current = node;
        loop {
            if self.node(current).file.is_some() {
                return self.source_location(current);
            }
            let next = match self.kind(current) {
                NodeKind::AssertionExpr(
                    AssertionExprKind::Simple { expr, .. }
                    | AssertionExprKind::SequenceWithMatch { expr, .. }
                    | AssertionExprKind::StrongWeak { expr, .. },
                ) => Some(*expr),
                NodeKind::AssertionExpr(AssertionExprKind::Binary { left, .. }) => Some(*left),
                NodeKind::AssertionExpr(AssertionExprKind::FirstMatch { sequence, .. }) => {
                    Some(*sequence)
                }
                NodeKind::AssertionExpr(AssertionExprKind::SequenceConcat { elements, .. }) => {
                    elements.first().copied()
                }
                _ => None,
            };
            match next {
                Some(next) => current = next,
                None => return self.source_location(node),
            }
        }
    }

    fn assertion_location(&self, node: NodeId, origin: NodeId) -> String {
        let location = self.source_location(node);
        if location == "<unknown>:0:0" {
            self.source_location(origin)
        } else {
            location
        }
    }

    /// Lower one property expression while carrying metadata inherited from
    /// an enclosing named property/sequence instance. Slang has already
    /// expanded assertion actuals into the owned instance body, so recursive
    /// lowering preserves the binding semantics without reinterpreting source
    /// text or formal names.
    fn lower_property_inner(
        &mut self,
        path: &str,
        root: NodeId,
        inherited_clock: Option<(usize, bool, Option<NodeId>)>,
        inherited_disable: Option<usize>,
        origin: NodeId,
    ) -> Result<PropertyParts, String> {
        self.check_stack(root)?;
        let mut current = root;
        let mut clock = inherited_clock;
        let mut disable = inherited_disable;
        let mut abort = None;
        loop {
            match self.kind(current) {
                NodeKind::AssertionExpr(AssertionExprKind::Clocking { expr, .. }) => {
                    // Juxtaposed clocking events nullify the outer one
                    // (`@(d) @(c) x` is `@(c) x`, 16.14.3), as does a
                    // property clock under an enclosing context clock.
                    let expr = *expr;
                    let event = self.assertion_event_clock(path, current)?;
                    clock = Some((event.signal, event.posedge, event.gate));
                    current = expr;
                }
                NodeKind::AssertionExpr(AssertionExprKind::DisableIff {
                    condition, expr, ..
                }) => {
                    let (condition, expr) = (*condition, *expr);
                    let condition = match self.inferred_disable(condition) {
                        Some(Some(default)) => default,
                        // `disable iff (1'b0)` never disables.
                        Some(None) => {
                            current = expr;
                            continue;
                        }
                        None => condition,
                    };
                    let signal = self.lower_disable_condition(path, condition)?;
                    match disable {
                        None => disable = Some(signal),
                        Some(existing) if existing == signal => {}
                        Some(_) => {
                            return Err(crate::sim::codegen::error::located(
                                &self.assertion_location(current, origin),
                                "multiple disable iff conditions in concurrent assertion",
                            ));
                        }
                    }
                    current = expr;
                }
                NodeKind::AssertionExpr(AssertionExprKind::Abort {
                    condition,
                    expr,
                    reject,
                    sync,
                }) => {
                    if abort.is_some() {
                        return Err(crate::sim::codegen::error::located(
                            &self.assertion_location(current, origin),
                            "nested accept_on/reject_on controls are not supported in concurrent assertion",
                        ));
                    }
                    abort = Some((*condition, *reject, *sync));
                    current = *expr;
                }
                _ => break,
            }
        }

        // An assertion instance's body is an owned, already-bound assertion
        // expression. Re-enter it with the clock/disable metadata collected
        // above. This admits named sequence/property use while retaining the
        // exact declaration argument/default expansion performed by Slang.
        if let Some(instance) = match self.kind(current) {
            NodeKind::AssertionExpr(AssertionExprKind::Simple {
                expr,
                repeated: false,
                repetition: None,
            }) => match self.kind(*expr) {
                NodeKind::Expr(ExprKind::AssertionInstance { .. }) => Some(*expr),
                _ => None,
            },
            _ => None,
        } {
            let capture_at_attempt_entry = self.assertion_instance_depth == 0;
            // The instance's initialized locals start with each attempt of
            // the property (16.10).
            let enclosing = self.assertion_property_locals.len();
            let locals = self.instance_initialized_locals(instance);
            self.assertion_property_locals.extend(locals);
            let parts =
                self.lower_assertion_instance(instance, capture_at_attempt_entry, |this, body| {
                    this.lower_property_inner(path, body, clock, disable, origin)
                });
            self.assertion_property_locals.truncate(enclosing);
            let mut parts =
                parts?.ok_or_else(|| "assertion instance body is missing".to_owned())?;
            if let Some((condition_node, reject, sync)) = abort {
                if parts.abort_condition.is_some() {
                    return Err(crate::sim::codegen::error::located(
                        &self.assertion_location(current, origin),
                        "nested accept_on/reject_on controls are not supported in concurrent assertion",
                    ));
                }
                let condition = self.lower_abort_condition(
                    path,
                    condition_node,
                    SampledClock {
                        signal: parts.clock_signal,
                        posedge: parts.posedge,
                        gate: parts.clock_gate,
                    },
                )?;
                parts.abort_condition = Some(condition);
                parts.abort_reject = reject;
                parts.abort_sync = sync;
            }
            return Ok(parts);
        }

        // The attempts start on the semantic leading clock (16.17.1); the
        // clock written above, inferred from the procedure (16.15.6) or the
        // default (16.17 a)) flows into the property's unclocked parts.
        let explicit = clock.map(|(signal, posedge, gate)| SampledClock {
            signal,
            posedge,
            gate,
        });
        let clocks = self.resolve_assertion_clocks(path, current, explicit, origin)?;
        let flowing = clocks.context.unwrap_or(clocks.leading);
        let (clock_signal, posedge, clock_gate) = (
            clocks.leading.signal,
            clocks.leading.posedge,
            clocks.leading.gate,
        );
        let (antecedent_node, consequent_node, overlapped) = match self.kind(current) {
            NodeKind::AssertionExpr(AssertionExprKind::Binary {
                op: AssertionBinaryOp::OverlappedImplication,
                left,
                right,
            }) => (Some(*left), *right, true),
            NodeKind::AssertionExpr(AssertionExprKind::Binary {
                op: AssertionBinaryOp::NonOverlappedImplication,
                left,
                right,
            }) => (Some(*left), *right, false),
            // Conditional properties are admitted in the bounded one-cycle
            // subset below.  Keeping the whole conditional as the consequent
            // preserves its sampled condition and avoids treating the two
            // branches as independent assertion instances.
            NodeKind::AssertionExpr(AssertionExprKind::Conditional { .. }) => (None, current, true),
            NodeKind::AssertionExpr(_) => (None, current, true),
            _ => {
                return Err(crate::sim::codegen::error::located(
                    &self.assertion_location(current, origin),
                    "unsupported concurrent assertion property",
                ))
            }
        };
        let leading_clock = SampledClock {
            signal: clock_signal,
            posedge,
            gate: clock_gate,
        };
        let previous_clock = self.sampled_clock;
        let previous_leading = self.assertion_leading_clock.replace(leading_clock);
        self.sampled_clock = Some(flowing);
        let consequent_clock = match antecedent_node
            .and_then(|antecedent| self.implication_end_clocking(antecedent))
        {
            Some(clocking) => match self.assertion_flow_clock(path, clocking) {
                Ok(clock) => Some(clock),
                Err(error) => {
                    self.sampled_clock = previous_clock;
                    self.assertion_leading_clock = previous_leading;
                    return Err(error);
                }
            },
            None => None,
        };
        // Locals live in sequence attempts, so a property that initializes
        // locals runs on the sequence engine.
        let use_engine = !matches!(
            self.kind(current),
            NodeKind::AssertionExpr(AssertionExprKind::Conditional { .. })
        ) && (!self.assertion_property_locals.is_empty()
            || antecedent_node.is_some_and(|node| self.sequence_requires_engine(node))
            || self.sequence_requires_engine(consequent_node));
        let previous_local_init = self.assertion_property_local_init;
        let expressions = (|| {
            if use_engine {
                // The antecedent's attempt starts with the property's and
                // initializes its locals; the consequent inherits them.
                self.assertion_property_local_init = PropertyLocalInit::Here;
                if antecedent_node.is_some() {
                    self.assertion_forced_locals = self.assertion_property_locals.clone();
                }
                let antecedent = antecedent_node
                    .map(|node| self.lower_sequence(path, node, "antecedent"))
                    .transpose()?;
                if antecedent.is_some() {
                    self.assertion_property_local_init = PropertyLocalInit::Inherited;
                }
                // The consequent is clocked by the antecedent's end clock
                // (decision A13-D1).
                if let Some(clock) = consequent_clock {
                    self.sampled_clock = Some(clock);
                }
                let consequent = self.lower_sequence(path, consequent_node, "consequent")?;
                Ok::<_, String>((None, None, antecedent, Some(consequent)))
            } else {
                let antecedent = antecedent_node
                    .map(|node| self.lower_simple_assertion_expr(path, node, "antecedent"))
                    .transpose()?;
                if let Some(clock) = consequent_clock {
                    self.sampled_clock = Some(clock);
                }
                let consequent = if matches!(
                    self.kind(consequent_node),
                    NodeKind::AssertionExpr(AssertionExprKind::Conditional { .. })
                ) {
                    self.lower_one_cycle_assertion(path, consequent_node, "consequent")?
                } else {
                    self.lower_simple_assertion_expr(path, consequent_node, "consequent")?
                };
                Ok::<_, String>((antecedent, Some(consequent), None, None))
            }
        })();
        self.sampled_clock = previous_clock;
        self.assertion_leading_clock = previous_leading;
        self.assertion_property_local_init = previous_local_init;
        self.assertion_forced_locals.clear();
        let (antecedent, consequent, antecedent_sequence, consequent_sequence) = expressions
            .map_err(|error| {
                let name = &self.node(origin).name;
                let name = if name.is_empty() {
                    String::new()
                } else {
                    format!(" `{name}`")
                };
                self.locate_error(origin, format!("{error} (assertion{name})"))
            })?;
        let (abort_condition, abort_reject, abort_sync) = match abort {
            Some((condition_node, reject, sync)) => (
                Some(self.lower_abort_condition(path, condition_node, leading_clock)?),
                reject,
                sync,
            ),
            None => (None, false, false),
        };
        Ok(PropertyParts {
            clock_signal,
            posedge,
            clock_gate,
            disable_signal: disable,
            antecedent,
            consequent,
            antecedent_sequence,
            consequent_sequence,
            overlapped,
            abort_condition,
            abort_reject,
            abort_sync,
        })
    }

    /// The explicit semantic leading clock of `node` (16.17.1), if it has
    /// one and inherits none.
    pub(super) fn explicit_leading_clock(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<SampledClock>, String> {
        Ok(self.semantic_leading_clocks(path, node)?.explicit())
    }

    fn lower_abort_condition(
        &mut self,
        path: &str,
        node: NodeId,
        clock: SampledClock,
    ) -> Result<IrExpr, String> {
        let previous_clock = self.sampled_clock;
        self.sampled_clock = Some(clock);
        let result = self.lower_boolean_expr(path, node);
        self.sampled_clock = previous_clock;
        let condition = result?;
        if condition.is_real() || !self.sampled_compatible(&condition) {
            return Err(self.sampled_operand_error(
                &condition,
                format!(
                    "accept_on/reject_on condition must be a packed sampled expression in `{path}`"
                ),
            ));
        }
        Ok(condition)
    }

    /// Lower a sampled-value clocking event argument (SV 16.9.3). Any legal
    /// event expression is admitted: a single edge of a direct packed signal
    /// is detected at that signal's write, and every other event list
    /// (`or`, `edge`, value changes, named or clocking-block events,
    /// expression edges) becomes an event clock.
    pub(super) fn lower_sampled_clock_event(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<SampledClockSource, String> {
        let NodeKind::Expr(ExprKind::ClockingEvent { specs }) = self.kind(node) else {
            return Err(format!(
                "sampled-value clock must be a clocking event in `{path}`"
            ));
        };
        let specs = specs.clone();
        self.sampled_clock_source(path, specs)
    }

    fn sampled_clock_source(
        &mut self,
        path: &str,
        specs: Vec<EventSpec>,
    ) -> Result<SampledClockSource, String> {
        // `$global_clock` is the global clocking block's event (14.14).
        let specs = match specs.as_slice() {
            [EventSpec::Named(event) | EventSpec::AnyChange { sig: event }] if matches!(self.kind(*event), NodeKind::SysCall { name } if name == "$global_clock") => {
                self.global_clocking_events(path)?
            }
            _ => specs,
        };
        if let [spec] = specs.as_slice() {
            if let Some((event, posedge, gate)) = flatten_clock_spec(spec) {
                if let Some(signal) = self.direct_sampled_clock_signal(path, event) {
                    return Ok(SampledClockSource::Edge(SampledClock {
                        signal,
                        posedge,
                        gate,
                    }));
                }
            }
        }
        if specs.is_empty() {
            return Err(format!("sampled-value clock has no event in `{path}`"));
        }
        Ok(SampledClockSource::Events(specs))
    }

    /// The active packed signal an edge names directly, if any; expression
    /// edges and other storage are waited on through an event clock instead.
    fn direct_sampled_clock_signal(&mut self, path: &str, event: NodeId) -> Option<usize> {
        let expression = self.lower_expr(path, event).ok()?;
        let IrExprKind::SigRead(signal) = expression.kind() else {
            return None;
        };
        matches!(
            self.model.signals.get(*signal),
            Some(IrSignal {
                fixed_default: None,
                ty: IrType::Packed { .. },
                omit: false,
                ..
            })
        )
        .then_some(*signal)
    }

    /// The global clocking blocks by the scope that declares them.
    fn global_clocking_blocks(&self) -> &HashMap<NodeId, Vec<NodeId>> {
        self.global_clocking_blocks.get_or_init(|| {
            let mut blocks = HashMap::<_, Vec<_>>::new();
            for (block, info) in self.db.clocking_blocks() {
                if let Some(scope) = self.node(*block).parent.filter(|_| info.is_global) {
                    blocks.entry(scope).or_default().push(*block);
                }
            }
            blocks
        })
    }

    /// Resolve the single global clocking block used by the 2009 global
    /// sampled-value functions.
    pub(super) fn lower_global_sampled_clock(
        &mut self,
        path: &str,
    ) -> Result<SampledClockSource, String> {
        let blocks = self.global_clocking_blocks().get(&self.inst);
        let Some(block) = blocks
            .and_then(|blocks| match blocks.as_slice() {
                [block] => Some(*block),
                _ => None,
            })
            .and_then(|block| self.db.clocking_block(block))
        else {
            return Err(format!(
                "global sampled-value function requires exactly one global clocking block in `{path}`"
            ));
        };
        let specs = block.event_specs.clone();
        self.sampled_clock_source(path, specs)
    }

    /// The default clocking event visible in the current elaborated instance:
    /// a `default clocking` block or declaration of the nearest enclosing
    /// scope (SV 14.12), so identically named blocks in sibling instances stay
    /// independent.
    pub(super) fn default_sampled_clock_source(
        &mut self,
        path: &str,
    ) -> Result<Option<SampledClockSource>, String> {
        let Some(block) = self.default_clocking_block(self.inst) else {
            return Ok(None);
        };
        let Some(info) = self.db.clocking_block(block) else {
            return Ok(None);
        };
        let specs = info.event_specs.clone();
        let specs = self.checker_inferred_event_specs(&specs)?.unwrap_or(specs);
        self.sampled_clock_source(path, specs).map(Some)
    }

    /// The default clock of a concurrent assertion: a direct signal edge, or
    /// a pulse clock for any other clocking event.
    pub(super) fn lower_default_sampled_clock(
        &mut self,
        path: &str,
    ) -> Result<Option<SampledClock>, String> {
        match self.default_sampled_clock_source(path)? {
            None => Ok(None),
            Some(SampledClockSource::Edge(clock)) => Ok(Some(clock)),
            Some(SampledClockSource::Events(specs)) => {
                self.assertion_clock_from_specs(path, &specs, 0).map(Some)
            }
        }
    }

    /// Infer a sampled-value clock from one direct event-control spec. A
    /// process may have an event list or a non-edge sensitivity; those forms
    /// remain valid process controls but cannot identify one history domain.
    pub(super) fn lower_sampled_clock_spec(
        &mut self,
        path: &str,
        specs: &[EventSpec],
    ) -> Result<Option<SampledClock>, String> {
        let [spec] = specs else {
            return Ok(None);
        };
        let Some((event, posedge, gate)) = flatten_clock_spec(spec) else {
            return Ok(None);
        };
        let signal = self.lower_assertion_signal(path, event, "inferred sampled clock")?;
        Ok(Some(SampledClock {
            signal,
            posedge,
            gate,
        }))
    }

    /// Intern a sampled-value clock. `gate` is the `$past` gating
    /// expression; an edge's own `iff` joins it, and both read current values
    /// when the clock occurs (`ev iff expression2`, SV 16.9.3). Identical
    /// clocks share one entry and therefore one set of ticks.
    pub(super) fn intern_sampled_clock(
        &mut self,
        path: &str,
        source: SampledClockSource,
        gate: Option<IrExpr>,
    ) -> Result<usize, String> {
        match source {
            SampledClockSource::Edge(clock) => {
                let mut gate = gate;
                if let Some(node) = clock.gate {
                    let iff = self.lower_boolean_expr(path, node)?;
                    if iff.is_real() || !self.sampled_compatible(&iff) {
                        return Err(self.sampled_operand_error(
                            &iff,
                            format!(
                                "sampled clock `iff` condition must be a static packed expression in `{path}`"
                            ),
                        ));
                    }
                    self.reject_queued_read(&iff, "the clock's `iff` condition")?;
                    gate = Some(match gate {
                        Some(gate) => IrExpr::new(
                            IrExprKind::Bin {
                                op: IrBinOp::LogAnd,
                                a: Box::new(iff),
                                b: Box::new(gate),
                            },
                            1,
                            false,
                            None,
                        ),
                        None => iff,
                    });
                }
                let kind = IrSampledClockKind::Edge {
                    signal: clock.signal,
                    posedge: clock.posedge,
                };
                let key = format!("{kind:?} {gate:?}");
                if let Some(index) = self.sampled_clock_keys.get(&key) {
                    return Ok(*index);
                }
                let index = self.model.sampled_clocks.len();
                self.model
                    .sampled_clocks
                    .push(IrSampledClock::new(kind, gate));
                self.sampled_clock_keys.insert(key, index);
                Ok(index)
            }
            SampledClockSource::Events(specs) => {
                let key = format!("events {specs:?} {gate:?}");
                if let Some(index) = self.sampled_clock_keys.get(&key) {
                    return Ok(*index);
                }
                let inst = self.inst;
                let (specs, pre_fns) = {
                    let mut ctx = EmitCtx::new(self, path.to_owned(), inst, "0", None, false);
                    // The gate joins every event's qualifier, so the waiting
                    // process wakes only for events whose gate held when they
                    // occurred; the tick itself is then ungated.
                    let specs = match &gate {
                        Some(gate) => ctx.lower_event_specs_gated(&specs, gate)?,
                        None => ctx.lower_event_specs(&specs)?,
                    };
                    (specs, std::mem::take(&mut ctx.pre_fns))
                };
                let index = self.model.sampled_clocks.len();
                self.model
                    .sampled_clocks
                    .push(IrSampledClock::new(IrSampledClockKind::Event, None));
                self.sampled_clock_keys.insert(key, index);
                self.sampled_event_clocks.push(PendingSampledEventClock {
                    clock: index,
                    pulse: false,
                    path: path.to_owned(),
                    specs,
                    pre_fns,
                });
                Ok(index)
            }
        }
    }

    /// Intern the history of `sample` on `clock`, retaining the deepest
    /// `$past` tick count any sharing call reads (at least 1 for the value
    /// change functions).
    pub(super) fn intern_sampled_domain(
        &mut self,
        clock: usize,
        sample: IrExpr,
        history_ticks: u64,
    ) -> usize {
        let history_ticks = history_ticks.max(1);
        let key = format!("{clock} {sample:?}");
        if let Some(index) = self.sampled_domain_keys.get(&key) {
            let domain = &mut self.model.sampled_domains[*index];
            domain.history_ticks = domain.history_ticks.max(history_ticks);
            return *index;
        }
        let index = self.model.sampled_domains.len();
        self.model
            .sampled_domains
            .push(IrSampledDomain::new(clock, sample, history_ticks));
        self.sampled_domain_keys.insert(key, index);
        index
    }

    /// One looping process per event clock: wait on the clocking event, then
    /// record the tick. Returns the process names so they start first.
    pub(super) fn emit_sampled_clock_processes(&mut self) -> Vec<String> {
        let mut names = Vec::new();
        for pending in std::mem::take(&mut self.sampled_event_clocks) {
            let (stem, tick, reason) = if pending.pulse {
                // The pulse skips a clock that already rose in this slot.
                let name = self.model.signals[pending.clock].c_name.clone();
                self.model.clocking_history.insert(name);
                (
                    format!("assertion_clock_{}", pending.clock),
                    IrStmt::AssertionClockPulse {
                        signal: pending.clock,
                    },
                    format!("assertion clock {} in {}", pending.clock, pending.path),
                )
            } else {
                (
                    format!("sampled_clock_{}", pending.clock),
                    IrStmt::SampledClockTick {
                        clock: pending.clock,
                    },
                    format!("sampled-value clock {} in {}", pending.clock, pending.path),
                )
            };
            let name = self.new_fn_name(&pending.path, &stem);
            let origin = if pending.pulse {
                "assertion_clock"
            } else {
                "sampled_clock"
            };
            self.model.processes.push(IrProcess::new_with_origin(
                name.clone(),
                format!("{}.{origin}", pending.path),
                IrShape::Loop,
                pending.pre_fns,
                vec![
                    IrStmt::WaitEvents {
                        specs: pending.specs,
                        refresh: false,
                        // The gate of a `$past` event clock is read at the
                        // event (AA-D6); assertion clocks read `iff` at the
                        // check (T1-D11).
                        gate_at_write: !pending.pulse,
                    },
                    tick,
                ],
                crate::sim::semantic::Origin::Synthetic { reason },
            ));
            names.push(name);
        }
        names
    }

    fn lower_assertion_signal(
        &mut self,
        path: &str,
        node: NodeId,
        role: &str,
    ) -> Result<usize, String> {
        let expression = self.lower_expr(path, node)?;
        let IrExprKind::SigRead(signal) = expression.kind() else {
            return Err(format!(
                "concurrent assertion {role} must be a direct packed signal at {path}"
            ));
        };
        let Some(IrSignal {
            fixed_default: None,
            ty: IrType::Packed { .. },
            omit: false,
            ..
        }) = self.model.signals.get(*signal)
        else {
            return Err(format!(
                "concurrent assertion {role} signal is not active packed storage at {path}"
            ));
        };
        Ok(*signal)
    }

    /// The signal whose truth disables a concurrent assertion. `disable iff`
    /// reads current, not sampled, values and acts asynchronously (16.13).
    /// Every condition, a single signal included, becomes a hidden one-bit
    /// net driven by a process sensitive to what the condition reads: like
    /// any such process it wakes at the check that sees a change (T1-D11) and
    /// reads the values current when it runs, so a change undone before that
    /// is no change. The net is shared by every assertion of the instance
    /// that names the same condition node (a `default disable iff` names one
    /// node for all), or the same single signal.
    pub(super) fn lower_disable_condition(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<usize, String> {
        if let Some(signal) = self.disable_conditions.get(&(self.inst, node)) {
            return Ok(*signal);
        }
        let single = match self.lower_expr(path, node)?.kind() {
            IrExprKind::SigRead(signal) => Some(*signal),
            _ => None,
        };
        if let Some(signal) = single.and_then(|read| self.disable_signal_conditions.get(&read)) {
            let signal = *signal;
            self.disable_conditions.insert((self.inst, node), signal);
            return Ok(signal);
        }
        let condition = self.lower_boolean_expr(path, node)?;
        if condition.is_real() || !self.sampled_compatible(&condition) {
            return Err(self.sampled_operand_error(
                &condition,
                format!(
                    "disable iff condition must be a side-effect-free packed expression at {path}"
                ),
            ));
        }
        self.reject_queued_read(&condition, "the `disable iff` condition")?;
        let value = property_truth(condition);
        let signal = self.model.signals.len();
        self.model.signals.push(IrSignal {
            fixed_default: None,
            c_name: format!("llg_disable_cond_{signal}"),
            hdl_name: None,
            ty: IrType::Packed {
                width: 1,
                signed: false,
                two_state: false,
            },
            net_driver: None,
            net_alias: Vec::new(),
            alias: None,
            omit: false,
        });
        self.disable_conditions.insert((self.inst, node), signal);
        if let Some(read) = single {
            self.disable_signal_conditions.insert(read, signal);
        }
        let reads = self.collect_read_signals(path, node)?;
        let shape = if reads.is_empty() {
            IrShape::RunOnce
        } else {
            IrShape::SensLoop { reads }
        };
        let process_name = self.new_fn_name(path, "disable_condition");
        self.model.processes.push(IrProcess::new_with_origin(
            process_name,
            format!("{path}.disable_condition"),
            shape,
            Vec::new(),
            vec![IrStmt::Assign {
                lhs: IrLhs::Whole(signal),
                rhs: value,
                nba: false,
            }],
            crate::sim::semantic::Origin::Synthetic {
                reason: format!("disable iff condition in {path}"),
            },
        ));
        Ok(signal)
    }

    fn lower_simple_assertion_expr(
        &mut self,
        path: &str,
        node: NodeId,
        role: &str,
    ) -> Result<IrExpr, String> {
        let NodeKind::AssertionExpr(AssertionExprKind::Simple {
            expr,
            repeated,
            repetition,
        }) = self.kind(node)
        else {
            return Err(format!(
                "concurrent assertion {role} must be a simple sequence at {path}"
            ));
        };
        if *repeated || repetition.is_some() {
            return Err(format!(
                "sequence repetition requires automaton lowering in concurrent assertion {role} at {path}"
            ));
        }
        let expr = *expr;
        if matches!(
            self.kind(expr),
            NodeKind::Expr(ExprKind::AssertionInstance { .. })
        ) {
            // A named sequence instance whose body is one Boolean (16.8):
            // that body, with the instance's formals bound to its actuals.
            // It has no local variable formal to capture
            // (`sequence_requires_engine`).
            return self
                .lower_assertion_instance(expr, false, |this, body| {
                    this.lower_simple_assertion_expr(path, body, role)
                })?
                .ok_or_else(|| "assertion instance body is missing".to_owned());
        }
        let expression = self.lower_boolean_expr(path, expr)?;
        if expression.is_real() || !self.sampled_compatible(&expression) {
            return Err(self.unsupported_sampled_expression(path, expr, role, &expression));
        }
        Ok(expression)
    }

    fn sequence_requires_engine(&self, node: NodeId) -> bool {
        match self.kind(node) {
            NodeKind::AssertionExpr(AssertionExprKind::Simple {
                expr,
                repetition,
                repeated,
            }) => {
                repetition.is_some()
                    || *repeated
                    || match self.kind(*expr) {
                        // A local variable formal (16.8.2) is a local
                        // variable of each attempt, which only the sequence
                        // engine keeps.
                        NodeKind::Expr(ExprKind::AssertionInstance { body, bindings, .. }) => {
                            bindings.iter().any(|binding| {
                                self.db.assertion_formal_direction(binding.formal).is_some()
                            }) || self.sequence_requires_engine(*body)
                        }
                        _ => false,
                    }
            }
            NodeKind::AssertionExpr(AssertionExprKind::SequenceConcat { .. })
            | NodeKind::AssertionExpr(AssertionExprKind::SequenceWithMatch { .. })
            | NodeKind::AssertionExpr(AssertionExprKind::Unary { .. })
            | NodeKind::AssertionExpr(AssertionExprKind::Binary { .. })
            | NodeKind::AssertionExpr(AssertionExprKind::FirstMatch { .. }) => true,
            NodeKind::AssertionExpr(AssertionExprKind::Clocking { expr, .. }) => {
                self.assertion_clock_changes.contains(&node) || self.sequence_requires_engine(*expr)
            }
            NodeKind::AssertionExpr(AssertionExprKind::DisableIff { expr, .. }) => {
                self.sequence_requires_engine(*expr)
            }
            _ => true,
        }
    }

    fn lower_sequence(
        &mut self,
        path: &str,
        node: NodeId,
        role: &str,
    ) -> Result<IrSequence, String> {
        self.lower_sequence_unlocated(path, node, role)
            .map_err(|error| self.locate_error(node, error))
    }

    /// [`Self::lower_sequence`] before its failure is located.
    fn lower_sequence_unlocated(
        &mut self,
        path: &str,
        node: NodeId,
        role: &str,
    ) -> Result<IrSequence, String> {
        let previous_locals = self.assertion_local_bindings.take();
        let previous_initializers = self.assertion_local_initializers.take();
        self.assertion_local_bindings = Some(HashMap::new());
        self.assertion_local_initializers = Some(HashMap::new());
        let forced = std::mem::take(&mut self.assertion_forced_locals);
        let carried = std::mem::take(&mut self.assertion_carried_locals);
        let mut builder = SequenceBuilder::new();
        let result = self
            .lower_sequence_fragment(path, node, &mut builder, role)
            .and_then(|fragment| {
                for local in &forced {
                    if let Some(binding) = self.assertion_local_binding(*local)? {
                        self.ensure_assertion_local_initializer(path, *local, binding)?;
                    }
                }
                // A graph without locals passes its inherited locals on
                // unchanged; one with locals passes on only its own, so it
                // takes the carried ones in as well.
                if self
                    .assertion_local_bindings
                    .as_ref()
                    .is_some_and(|bindings| !bindings.is_empty())
                {
                    for local in &carried {
                        self.assertion_local_binding(*local)?;
                    }
                }
                Ok(fragment)
            })
            .and_then(|fragment| {
                let locals = self.assertion_local_table();
                let mut initializers = Vec::new();
                if let Some(initializer_map) = self.assertion_local_initializers.as_ref() {
                    for (target, initializer) in initializer_map {
                        let Some(binding) = self
                            .assertion_local_bindings
                            .as_ref()
                            .and_then(|bindings| bindings.get(target))
                        else {
                            return Err("assertion local initializer has no local slot".to_owned());
                        };
                        // 16.10: formals are initialized before declared
                        // locals, which follow their declaration order.
                        let declared = self.db.assertion_local_initializer(*target).is_some();
                        let node = self.node(*target);
                        initializers.push((
                            (declared, node.line, node.col, binding.slot),
                            binding.slot,
                            initializer.clone(),
                        ));
                    }
                }
                initializers.sort_by_key(|(order, _, _)| *order);
                let initializer_slots = initializers.iter().map(|(_, slot, _)| *slot).collect();
                let initializers = initializers
                    .into_iter()
                    .map(|(_, _, initializer)| initializer)
                    .collect();
                builder.finish(fragment, locals, initializers, initializer_slots)
            });
        self.assertion_local_bindings = previous_locals;
        self.assertion_local_initializers = previous_initializers;
        result
    }

    /// The local slots of the sequence graph being lowered, in slot order;
    /// a local's declaration identifies it across graphs.
    fn assertion_local_table(&self) -> Vec<IrSequenceLocal> {
        let mut local_bindings = self
            .assertion_local_bindings
            .as_ref()
            .into_iter()
            .flat_map(|bindings| bindings.iter().map(|(node, binding)| (*node, *binding)))
            .collect::<Vec<_>>();
        local_bindings.sort_by_key(|(_, binding)| binding.slot);
        local_bindings
            .iter()
            .map(|(node, binding)| IrSequenceLocal {
                declaration: node.index() as u64 + 1,
                width: binding.width,
                signed: binding.signed,
                two_state: binding.two_state,
            })
            .collect()
    }

    fn lower_sequence_fragment(
        &mut self,
        path: &str,
        node: NodeId,
        builder: &mut SequenceBuilder,
        role: &str,
    ) -> Result<SequenceFragment, String> {
        self.check_stack(node)?;
        self.check_multiclocked_sequence_operator(node)?;
        match self.kind(node) {
            NodeKind::AssertionExpr(AssertionExprKind::Simple {
                expr,
                repeated,
                repetition,
            }) => {
                if !*repeated && repetition.is_none() {
                    if let Some(fragment) =
                        self.lower_instance_with_locals(path, *expr, builder, role)?
                    {
                        return Ok(fragment);
                    }
                    let capture_at_attempt_entry =
                        self.assertion_instance_depth == 0 && builder.next_state == 0;
                    if let Some(result) = self.lower_assertion_instance(
                        *expr,
                        capture_at_attempt_entry,
                        |this, body| this.lower_sequence_fragment(path, body, builder, role),
                    )? {
                        return Ok(result);
                    }
                }
                if let (Some(repetition), NodeKind::Expr(ExprKind::AssertionInstance { body, .. })) =
                    (repetition, self.kind(*expr))
                {
                    if !self.one_cycle_form(*body) {
                        // A repeated multi-cycle named sequence instance.
                        let instance = *expr;
                        let mut lower_copy = |this: &mut Self, builder: &mut SequenceBuilder| {
                            if let Some(fragment) = this
                                .lower_instance_with_locals(path, instance, builder, role)?
                            {
                                return Ok(fragment);
                            }
                            this.lower_assertion_instance(instance, false, |this, body| {
                                this.lower_sequence_fragment(path, body, builder, role)
                            })?
                            .ok_or_else(|| "assertion instance body is missing".to_owned())
                        };
                        let first = lower_copy(self, builder)?;
                        return self.lower_sequence_repetition(
                            path,
                            builder,
                            first,
                            repetition,
                            &mut lower_copy,
                        );
                    }
                }
                let atom = self.lower_sequence_atom(path, *expr, role)?;
                if let Some(repetition) = repetition {
                    if !*repeated {
                        return Err(format!(
                            "invalid sequence repetition metadata in concurrent assertion {role} at {path}"
                        ));
                    }
                    self.lower_repetition(builder, atom, repetition, self.sampled_clock)
                } else {
                    let start = builder.state()?;
                    let accept = builder.state()?;
                    let clock = self.sampled_clock;
                    builder.edge_with_clock(start, accept, zero_range(), Some(atom), clock)?;
                    Ok(SequenceFragment {
                        empty: false,
                        start,
                        accept,
                        leading_clock: clock,
                        trailing_clock: clock,
                    })
                }
            }
            NodeKind::AssertionExpr(AssertionExprKind::SequenceConcat { elements, delays }) => {
                let mut result: Option<SequenceFragment> = None;
                // Whether the trailing maximal singly clocked run of the
                // elements so far admits an empty match (16.14.1).
                let mut segment_empty = false;
                for (index, element) in elements.iter().enumerate() {
                    // Clock flow is structural: an element's own clocking
                    // event does not flow out of it into later elements
                    // (16.14.3, F.5.1.1 `T_s((r1 ##1 r2), c)`).
                    let fragment = self.lower_sequence_fragment(path, *element, builder, role)?;
                    let delay = delays.get(index).cloned().unwrap_or_else(zero_range);
                    let changes = self.changes_clock_within(*element);
                    result = Some(if let Some(left) = result {
                        let previous = elements[index - 1];
                        self.check_multiclocked_concat(
                            node,
                            previous,
                            *element,
                            &delay,
                            segment_empty || fragment.empty,
                        )?;
                        segment_empty = if changes || self.changes_clock_within(previous) {
                            fragment.empty
                        } else {
                            segment_empty && fragment.empty && delay.min <= 1
                        };
                        builder.concatenate(left, fragment, delay)?
                    } else if delay.min == 0 && delay.max == Some(0) {
                        segment_empty = fragment.empty;
                        fragment
                    } else {
                        if changes {
                            self.check_multiclocked_concat(
                                node,
                                *element,
                                *element,
                                &delay,
                                fragment.empty,
                            )?;
                        }
                        segment_empty = false;
                        let start = builder.state()?;
                        let accept = builder.state()?;
                        builder.epsilon_with_clock(start, accept, zero_range(), self.sampled_clock)?;
                        let zero_delay = delay.min == 0;
                        let lead = builder.concatenate(SequenceFragment { empty: false, start, accept,
                            leading_clock: self.sampled_clock, trailing_clock: self.sampled_clock },
                            fragment, delay)?;
                        // `##[0:n] r` is `(1[*0] ##1 r) or ...` = `r or ...`
                        // (IEEE 1800-2009 F.3.4.2.2), so it keeps the empty
                        // match of `r` exactly like `##0 r`; the `1 ##` prefix
                        // models only the nonzero delays.
                        SequenceFragment { empty: fragment.empty && zero_delay, ..lead }
                    });
                }
                if let Some(result) = result { Ok(result) } else {
                    Ok(SequenceFragment { empty: true, start: builder.state()?, accept: builder.state()?,
                        leading_clock: self.sampled_clock, trailing_clock: self.sampled_clock })
                }
            }
            NodeKind::AssertionExpr(AssertionExprKind::SequenceWithMatch {
                expr,
                match_items,
                repetition,
                ..
            }) => {
                let (expr, match_items, repetition) = (*expr, match_items.clone(), repetition.clone());
                let fragment = self.lower_sequence_with_items(path, expr, &match_items, builder, role)?;
                let Some(repetition) = repetition else {
                    return Ok(fragment);
                };
                // Without items, a single-atom body keeps the Boolean
                // repetition automaton. Otherwise every copy of the body is
                // lowered again with its own items, so each iteration runs
                // them at its own end (16.10: `(a, x += d)[*3]` adds three
                // times), on the locals of its own thread.
                if match_items.is_empty() {
                    if let Ok(atom) = self.sequence_fragment_atom(builder, &fragment) {
                        return self.lower_repetition(
                            builder,
                            atom,
                            &repetition,
                            fragment.trailing_clock.or(self.sampled_clock),
                        );
                    }
                }
                self.lower_sequence_repetition(
                    path,
                    builder,
                    fragment,
                    &repetition,
                    &mut |this, builder| {
                        this.lower_sequence_with_items(path, expr, &match_items, builder, role)
                    },
                )
            }
            NodeKind::AssertionExpr(AssertionExprKind::FirstMatch {
                sequence,
                match_items,
            }) => {
                let fragment = self.lower_sequence_fragment(path, *sequence, builder, role)?;
                let previous_clock = self.sampled_clock;
                self.sampled_clock = fragment.trailing_clock.or(previous_clock);
                let lowered = match_items
                    .iter()
                    .map(|item| self.lower_assertion_match_item(path, *item, role))
                    .collect::<Result<Vec<_>, _>>();
                self.sampled_clock = previous_clock;
                let lowered = lowered?;
                if fragment.empty && !lowered.is_empty() {
                    return Err("sequence match items cannot attach to an empty match".to_owned());
                }
                builder.attach_match_items(fragment.accept, lowered)?;
                builder.first_match(fragment)
            }
            NodeKind::AssertionExpr(AssertionExprKind::Unary {
                op: AssertionUnaryOp::Not,
                expr,
                ranged: false,
                range: None,
            }) => {
                let atom = self.lower_one_cycle_assertion(path, *expr, role)?;
                let start = builder.state()?;
                let accept = builder.state()?;
                let clock = self.sampled_clock;
                builder.edge_with_clock(
                    start,
                    accept,
                    zero_range(),
                    Some(IrExpr::new(
                        IrExprKind::Un {
                            op: IrUnOp::LogNot,
                            a: Box::new(atom),
                        },
                        1,
                        false,
                        None,
                    )),
                    clock,
                )?;
                Ok(SequenceFragment {
                    empty: false,
                    start,
                    accept,
                    leading_clock: clock,
                    trailing_clock: clock,
                })
            }
            NodeKind::AssertionExpr(AssertionExprKind::Conditional { .. }) => {
                let atom = self.lower_one_cycle_assertion(path, node, role)?;
                let start = builder.state()?;
                let accept = builder.state()?;
                let clock = self.sampled_clock;
                builder.edge_with_clock(start, accept, zero_range(), Some(atom), clock)?;
                Ok(SequenceFragment {
                    empty: false,
                    start,
                    accept,
                    leading_clock: clock,
                    trailing_clock: clock,
                })
            }
            NodeKind::AssertionExpr(AssertionExprKind::Binary { op, left, right }) => {
                match op {
                    AssertionBinaryOp::Or => {
                        let start = builder.state()?;
                        let accept = builder.state()?;
                        let left = self.lower_sequence_fragment(path, *left, builder, role)?;
                        let right = self.lower_sequence_fragment(path, *right, builder, role)?;
                        builder.epsilon_with_clock(
                            start,
                            left.start,
                            zero_range(),
                            left.leading_clock.or(self.sampled_clock),
                        )?;
                        builder.epsilon_with_clock(
                            start,
                            right.start,
                            zero_range(),
                            right.leading_clock.or(self.sampled_clock),
                        )?;
                        builder.epsilon_with_clock(
                            left.accept,
                            accept,
                            zero_range(),
                            left.trailing_clock.or(self.sampled_clock),
                        )?;
                        builder.epsilon_with_clock(
                            right.accept,
                            accept,
                            zero_range(),
                            right.trailing_clock.or(self.sampled_clock),
                        )?;
                        Ok(SequenceFragment {
                            empty: left.empty || right.empty,
                            start,
                            accept,
                            leading_clock: left
                                .leading_clock
                                .or(right.leading_clock)
                                .or(self.sampled_clock),
                            trailing_clock: left
                                .trailing_clock
                                .or(right.trailing_clock)
                                .or(self.sampled_clock),
                        })
                    }
                    AssertionBinaryOp::And
                    | AssertionBinaryOp::Intersect
                    | AssertionBinaryOp::Throughout
                    | AssertionBinaryOp::Within
                        if self.one_cycle_form(*left) && self.one_cycle_form(*right) =>
                    {
                        // Every match of a one-cycle operand has length one,
                        // so all four operators reduce to one sampled `&&`
                        // atom with no runtime join.
                        let left = self.lower_one_cycle_assertion(path, *left, role)?;
                        let right = self.lower_one_cycle_assertion(path, *right, role)?;
                        let atom = IrExpr::new(
                            IrExprKind::Bin {
                                op: IrBinOp::LogAnd,
                                a: Box::new(left),
                                b: Box::new(right),
                            },
                            1,
                            false,
                            None,
                        );
                        let start = builder.state()?;
                        let accept = builder.state()?;
                        let clock = self.sampled_clock;
                        builder.edge_with_clock(start, accept, zero_range(), Some(atom), clock)?;
                        Ok(SequenceFragment {
                            empty: false,
                            start,
                            accept,
                            leading_clock: clock,
                            trailing_clock: clock,
                        })
                    }
                    AssertionBinaryOp::And
                    | AssertionBinaryOp::Intersect
                    | AssertionBinaryOp::Throughout
                    | AssertionBinaryOp::Within => {
                        let op = *op;
                        let (left, right) = (*left, *right);
                        self.lower_sequence_join(path, node, op, left, right, builder, role)
                    }
                    AssertionBinaryOp::Iff | AssertionBinaryOp::Implies => {
                        let atom = self.lower_one_cycle_assertion(path, node, role)?;
                        let start = builder.state()?;
                        let accept = builder.state()?;
                        let clock = self.sampled_clock;
                        builder.edge_with_clock(start, accept, zero_range(), Some(atom), clock)?;
                        Ok(SequenceFragment {
                            empty: false,
                            start,
                            accept,
                            leading_clock: clock,
                            trailing_clock: clock,
                        })
                    }
                    unsupported => Err(self.locate_error(
                        node,
                        format!(
                            "assertion binary operator {unsupported:?} is not supported in concurrent assertion {role} ({path})"
                        ),
                    )),
                }
            }
            NodeKind::AssertionExpr(AssertionExprKind::Clocking { expr, .. }) => {
                let clock = self.assertion_flow_clock(path, node)?;
                let previous_clock = self.sampled_clock;
                self.sampled_clock = Some(clock);
                let result = self.lower_sequence_fragment(path, *expr, builder, role);
                self.sampled_clock = previous_clock;
                result
            }
            NodeKind::AssertionExpr(AssertionExprKind::DisableIff { .. }) => Err(self.locate_error(
                node,
                format!(
                    "nested disable iff is not supported in concurrent assertion {role} ({path})"
                ),
            )),
            NodeKind::AssertionExpr(kind) => Err(format!(
                "assertion sequence form {kind:?} is not supported in concurrent assertion {role} at {path}"
            )),
            _ => Err(format!(
                "concurrent assertion {role} is not a sequence expression at {path}"
            )),
        }
    }

    /// Whether every match of `node` has length one, so that it can be
    /// lowered as one sampled Boolean by [`Self::lower_one_cycle_assertion`].
    /// This is a static per-site choice: such operands never need a runtime
    /// join thread.
    /// `(expr, items)`: the sequence and its match items, which run at every
    /// match of `expr` in source order (16.10, 16.11).
    fn lower_sequence_with_items(
        &mut self,
        path: &str,
        expr: NodeId,
        match_items: &[NodeId],
        builder: &mut SequenceBuilder,
        role: &str,
    ) -> Result<SequenceFragment, String> {
        let fragment = if matches!(self.kind(expr), NodeKind::AssertionExpr(_)) {
            self.lower_sequence_fragment(path, expr, builder, role)?
        } else {
            let atom = self.lower_sequence_atom(path, expr, role)?;
            let start = builder.state()?;
            let accept = builder.state()?;
            let clock = self.sampled_clock;
            builder.edge_with_clock(start, accept, zero_range(), Some(atom), clock)?;
            SequenceFragment {
                empty: false,
                start,
                accept,
                leading_clock: clock,
                trailing_clock: clock,
            }
        };
        if match_items.is_empty() {
            return Ok(fragment);
        }
        if fragment.empty {
            // 16.11: "It shall be an error to attach a subroutine call or any
            // sequence_match_item to a sequence that admits an empty match."
            return Err(self.locate_error(
                match_items[0],
                "sequence match items are attached to a sequence that admits an empty match (SV 16.11)",
            ));
        }
        let previous_clock = self.sampled_clock;
        self.sampled_clock = fragment.trailing_clock.or(previous_clock);
        let lowered = match_items
            .iter()
            .map(|item| self.lower_assertion_match_item(path, *item, role))
            .collect::<Result<Vec<_>, _>>();
        self.sampled_clock = previous_clock;
        let lowered = lowered?;
        if !builder
            .transitions
            .iter()
            .any(|transition| transition.to == fragment.accept && transition.match_count != 0)
        {
            builder.attach_match_items(fragment.accept, lowered)?;
            return Ok(fragment);
        }
        // An inner sequence's items already end on this state: these run on
        // a transition of their own into a fresh endpoint, after them.
        let accept = builder.state()?;
        builder.epsilon_with_clock(
            fragment.accept,
            accept,
            zero_range(),
            fragment.trailing_clock,
        )?;
        builder.attach_match_items(accept, lowered)?;
        Ok(SequenceFragment { accept, ..fragment })
    }

    fn one_cycle_form(&self, node: NodeId) -> bool {
        match self.kind(node) {
            NodeKind::AssertionExpr(AssertionExprKind::Simple {
                expr,
                repeated: false,
                repetition: None,
            }) => match self.kind(*expr) {
                NodeKind::Expr(ExprKind::AssertionInstance { body, .. }) => {
                    self.one_cycle_form(*body)
                }
                _ => true,
            },
            // A clock change makes the operand a tick of another clock, never
            // part of one sampled Boolean.
            NodeKind::AssertionExpr(AssertionExprKind::Clocking { expr, .. }) => {
                !self.assertion_clock_changes.contains(&node) && self.one_cycle_form(*expr)
            }
            NodeKind::AssertionExpr(AssertionExprKind::Unary {
                op: AssertionUnaryOp::Not,
                expr,
                ranged: false,
                range: None,
            }) => self.one_cycle_form(*expr),
            NodeKind::AssertionExpr(AssertionExprKind::Binary { op, left, right }) => {
                matches!(
                    op,
                    AssertionBinaryOp::And
                        | AssertionBinaryOp::Or
                        | AssertionBinaryOp::Iff
                        | AssertionBinaryOp::Implies
                ) && self.one_cycle_form(*left)
                    && self.one_cycle_form(*right)
            }
            NodeKind::AssertionExpr(AssertionExprKind::Conditional {
                if_expr,
                else_expr: Some(else_expr),
                ..
            }) => self.one_cycle_form(*if_expr) && self.one_cycle_form(*else_expr),
            _ => false,
        }
    }

    /// Lower `and`, `intersect`, `throughout` and `within` with multi-cycle
    /// operands to one runtime join (IEEE 1800-2009 16.9.5-16.9.10 and the
    /// Annex F reductions `e throughout s = e[*0:$] intersect s` and
    /// `s1 within s2 = (1[*0:$] ##1 s1 ##1 1[*0:$]) intersect s2`).
    #[allow(clippy::too_many_arguments)]
    fn lower_sequence_join(
        &mut self,
        path: &str,
        node: NodeId,
        op: AssertionBinaryOp,
        left: NodeId,
        right: NodeId,
        builder: &mut SequenceBuilder,
        role: &str,
    ) -> Result<SequenceFragment, String> {
        let items_before = builder.match_items.len();
        let clock = self.sampled_clock;
        let location = self.leading_location(node);
        let left = match op {
            AssertionBinaryOp::Throughout => {
                let atom = self.lower_one_cycle_assertion(path, left, role)?;
                self.lower_repetition(builder, atom, &unbounded_star(), clock)?
            }
            AssertionBinaryOp::Within => {
                let inner = self.lower_sequence_fragment(path, left, builder, role)?;
                let unit = AssertionRange {
                    min: 1,
                    max: Some(1),
                };
                let lead = self.lower_repetition(builder, true_atom(), &unbounded_star(), clock)?;
                let lead = builder.concatenate(lead, inner, unit.clone())?;
                let tail = self.lower_repetition(builder, true_atom(), &unbounded_star(), clock)?;
                builder.concatenate(lead, tail, unit)?
            }
            _ => self.lower_sequence_fragment(path, left, builder, role)?,
        };
        let right = self.lower_sequence_fragment(path, right, builder, role)?;
        if builder.match_items.len() != items_before {
            let name = match op {
                AssertionBinaryOp::And => "and",
                AssertionBinaryOp::Intersect => "intersect",
                AssertionBinaryOp::Throughout => "throughout",
                _ => "within",
            };
            return Err(crate::sim::codegen::error::located(
                &location,
                format!(
                    "local variable assignments inside `{name}` operands are not supported in \
                     concurrent assertion {role} ({path})"
                ),
            ));
        }
        let kind = if op == AssertionBinaryOp::And {
            IrSequenceJoinKind::And
        } else {
            IrSequenceJoinKind::Intersect
        };
        builder.join(kind, left, right).map_err(|error| {
            crate::sim::codegen::error::located(
                &location,
                format!("{error} in concurrent assertion {role} ({path})"),
            )
        })
    }

    /// Consecutive repetition of a general sequence. The body is lowered
    /// once per required copy (`first` is the already-lowered first copy);
    /// copies are chained with `##1`, copies from the lower bound on may
    /// end the repetition, and an unbounded upper bound loops the last copy
    /// back with `##1`. A body admitting the empty word lets every copy end
    /// the repetition, because empty iterations collapse (Annex F `R[*0]`).
    fn lower_sequence_repetition(
        &mut self,
        path: &str,
        builder: &mut SequenceBuilder,
        first: SequenceFragment,
        repetition: &AssertionRepetition,
        relower: &mut dyn FnMut(
            &mut Self,
            &mut SequenceBuilder,
        ) -> Result<SequenceFragment, String>,
    ) -> Result<SequenceFragment, String> {
        if repetition.kind != AssertionRepetitionKind::Consecutive {
            return Err(format!(
                "goto and nonconsecutive repetition apply only to Boolean operands at {path}"
            ));
        }
        let min = repetition.range.min;
        let max = repetition.range.max;
        if max.is_some_and(|max| max < min) {
            return Err("sequence repetition range is inverted".to_owned());
        }
        let start = builder.state()?;
        let accept = builder.state()?;
        let copies = max.unwrap_or(min.max(1));
        let unit = AssertionRange {
            min: 1,
            max: Some(1),
        };
        let mut previous: Option<SequenceFragment> = None;
        let mut current = first;
        for copy in 1..=copies {
            if copy > 1 {
                current = relower(self, builder)?;
            }
            match previous {
                None => builder.epsilon_with_clock(
                    start,
                    current.start,
                    zero_range(),
                    current.leading_clock,
                )?,
                Some(previous) => builder.epsilon_with_clock(
                    previous.accept,
                    current.start,
                    unit.clone(),
                    current.leading_clock.or(previous.trailing_clock),
                )?,
            }
            if copy >= min || first.empty {
                builder.epsilon_with_clock(
                    current.accept,
                    accept,
                    zero_range(),
                    current.trailing_clock,
                )?;
            }
            previous = Some(current);
        }
        if max.is_none() {
            builder.epsilon_with_clock(
                current.accept,
                current.start,
                unit,
                current.trailing_clock,
            )?;
        }
        Ok(SequenceFragment {
            empty: min == 0 || first.empty,
            start,
            accept,
            leading_clock: first.leading_clock,
            trailing_clock: first.trailing_clock,
        })
    }

    fn lower_sequence_atom(
        &mut self,
        path: &str,
        node: NodeId,
        role: &str,
    ) -> Result<IrExpr, String> {
        let capture_at_attempt_entry = self.assertion_instance_depth == 0;
        if let Some(result) =
            self.lower_assertion_instance(node, capture_at_attempt_entry, |this, body| {
                this.lower_one_cycle_assertion(path, body, role)
            })?
        {
            return Ok(result);
        }
        let expression = self.lower_boolean_expr(path, node)?;
        if expression.is_real() || !self.sampled_compatible(&expression) {
            return Err(self.unsupported_sampled_expression(path, node, role, &expression));
        }
        Ok(expression)
    }

    /// Lower a property expression that is known to complete on the current
    /// sampled tick. This is deliberately narrower than the full SVA
    /// property algebra: temporal implications and unbounded operators need
    /// attempt-level state and remain explicit fail-closed boundaries. The
    /// admitted boolean forms are useful for named property/sequence bodies,
    /// `not`, and one-cycle Boolean compositions already represented by the
    /// H22 automaton.
    fn lower_one_cycle_assertion(
        &mut self,
        path: &str,
        node: NodeId,
        role: &str,
    ) -> Result<IrExpr, String> {
        match self.kind(node) {
            NodeKind::AssertionExpr(AssertionExprKind::Simple {
                expr,
                repeated: false,
                repetition: None,
            }) => self.lower_sequence_atom(path, *expr, role).map(property_truth),
            NodeKind::AssertionExpr(AssertionExprKind::Clocking { expr, .. }) => {
                let clock = self.assertion_flow_clock(path, node)?;
                let previous_clock = self.sampled_clock;
                self.sampled_clock = Some(clock);
                let result = self.lower_one_cycle_assertion(path, *expr, role);
                self.sampled_clock = previous_clock;
                result
            }
            NodeKind::AssertionExpr(AssertionExprKind::DisableIff { .. }) => Err(self.locate_error(
                node,
                format!(
                    "nested disable iff is not supported in concurrent assertion {role} ({path})"
                ),
            )),
            NodeKind::AssertionExpr(AssertionExprKind::Unary {
                op: AssertionUnaryOp::Not,
                expr,
                ranged: false,
                range: None,
            }) => {
                let value = self.lower_one_cycle_assertion(path, *expr, role)?;
                Ok(IrExpr::new(
                    IrExprKind::Un {
                        op: IrUnOp::LogNot,
                        a: Box::new(value),
                    },
                    1,
                    false,
                    None,
                ))
            }
            NodeKind::AssertionExpr(AssertionExprKind::Binary { op, left, right })
                if matches!(
                    op,
                    AssertionBinaryOp::And
                        | AssertionBinaryOp::Or
                        | AssertionBinaryOp::Iff
                        | AssertionBinaryOp::Implies
                ) =>
            {
                let left = self.lower_one_cycle_assertion(path, *left, role)?;
                let right = self.lower_one_cycle_assertion(path, *right, role)?;
                let op = match op {
                    AssertionBinaryOp::And => IrBinOp::LogAnd,
                    AssertionBinaryOp::Or => IrBinOp::LogOr,
                    AssertionBinaryOp::Iff => IrBinOp::LogEquiv,
                    AssertionBinaryOp::Implies => IrBinOp::LogImpl,
                    _ => {
                        return Err(self.locate_error(
                            node,
                            format!(
                                "property expression operator {op:?} is not a one-cycle boolean form in {role} ({path})"
                            ),
                        ));
                    }
                };
                Ok(IrExpr::new(
                    IrExprKind::Bin {
                        op,
                        a: Box::new(left),
                        b: Box::new(right),
                    },
                    1,
                    false,
                    None,
                ))
            }
            NodeKind::AssertionExpr(AssertionExprKind::Conditional {
                condition,
                if_expr,
                else_expr,
            }) => {
                let condition = property_truth(self.lower_boolean_expr(path, *condition)?);
                let if_value = self.lower_one_cycle_assertion(path, *if_expr, role)?;
                let else_value = else_expr
                    .map(|expr| self.lower_one_cycle_assertion(path, expr, role))
                    .transpose()?
                    .ok_or_else(|| {
                        format!(
                            "conditional property without an else branch is not supported in {role} at {path}"
                        )
                    })?;
                if condition.is_real()
                    || if_value.is_real()
                    || else_value.is_real()
                    || !self.sampled_compatible(&condition)
                {
                    return Err(self.sampled_operand_error(
                        &condition,
                        format!(
                            "conditional property requires packed sampled expressions in {role} at {path}"
                        ),
                    ));
                }
                let width = if_value.width.max(else_value.width);
                let signed = if_value.signed && else_value.signed;
                let if_value = IrExpr::resize_to(if_value, width, signed);
                let else_value = IrExpr::resize_to(else_value, width, signed);
                Ok(IrExpr::new(
                    IrExprKind::Mux {
                        sel: Box::new(condition),
                        a: Box::new(if_value),
                        b: Box::new(else_value),
                    },
                    width,
                    signed,
                    None,
                ))
            }
            other => Err(self.locate_error(
                node,
                format!(
                    "property expression {other:?} is not a one-cycle boolean form in {role} ({path})"
                ),
            )),
        }
    }

    fn sequence_fragment_atom(
        &self,
        builder: &SequenceBuilder,
        fragment: &SequenceFragment,
    ) -> Result<IrExpr, String> {
        let mut candidate = None;
        for transition in &builder.transitions {
            if transition.from == fragment.start
                && transition.to == fragment.accept
                && transition.delay
                    == (IrSequenceRange {
                        min: 0,
                        max: Some(0),
                    })
            {
                if let Some(atom) = transition.atom {
                    candidate = builder.atoms.get(atom as usize).cloned();
                }
            }
        }
        candidate
            .ok_or_else(|| "sequence repetition requires a single sampled sequence atom".to_owned())
    }

    /// Match items are evaluated at their lowered sequence endpoint, in source
    /// order: an assignment/increment to a local assertion variable, or a
    /// subroutine call whose arguments are captured here and which runs in the
    /// Reactive region (16.11, see `match_calls`).
    fn lower_assertion_match_item(
        &mut self,
        path: &str,
        node: NodeId,
        role: &str,
    ) -> Result<IrExpr, String> {
        if self.is_match_item_call(node) {
            return self.lower_match_item_call(path, node);
        }
        let previous = self.lowering_assertion_match_item;
        self.lowering_assertion_match_item = true;
        let expression = self.lower_expr(path, node);
        self.lowering_assertion_match_item = previous;
        let expression = expression?;
        match expression.kind() {
            IrExprKind::Mutation(mutation) if is_sequence_local_lhs(&mutation.lhs) => {
                Ok(expression)
            }
            IrExprKind::Mutation(_) => Err(format!(
                "sequence match item must assign a local assertion variable in {role} at {path}"
            )),
            _ => Err(format!(
                "unsupported sequence match item in concurrent assertion {role} at {path}"
            )),
        }
    }

    fn lower_repetition(
        &mut self,
        builder: &mut SequenceBuilder,
        atom: IrExpr,
        repetition: &AssertionRepetition,
        clock: Option<SampledClock>,
    ) -> Result<SequenceFragment, String> {
        let min = repetition.range.min;
        let max = repetition.range.max;
        if max.is_some_and(|max| max < min) {
            return Err("sequence repetition range is inverted".to_owned());
        }
        let start = builder.state()?;
        let accept = builder.state()?;
        let negative = IrExpr::new(
            IrExprKind::Un {
                op: IrUnOp::LogNot,
                a: Box::new(atom.clone()),
            },
            1,
            false,
            None,
        );
        let unit = AssertionRange {
            min: 1,
            max: Some(1),
        };
        let mut cursor = start;
        let mut count = 0u32;
        // Positive paths only. An empty match is carried by the fragment,
        // never by an ordinary current-tick epsilon transition.
        let finite = max.unwrap_or(min.max(1));
        while count < finite {
            let next = builder.state()?;
            let delay = if count == 0 {
                zero_range()
            } else {
                unit.clone()
            };
            repetition_step(
                builder,
                cursor,
                next,
                delay,
                &atom,
                &negative,
                repetition.kind,
                clock,
            )?;
            count += 1;
            cursor = next;
            if count >= min {
                repetition_accept(builder, cursor, accept, &negative, repetition.kind, clock)?;
            }
        }
        if max.is_none() {
            repetition_step(
                builder,
                cursor,
                cursor,
                unit.clone(),
                &atom,
                &negative,
                repetition.kind,
                clock,
            )?;
        }
        if min == 0 && repetition.kind == AssertionRepetitionKind::Nonconsecutive {
            let tail = builder.state()?;
            builder.edge_with_clock(start, tail, zero_range(), Some(negative.clone()), clock)?;
            builder.edge_with_clock(tail, tail, unit, Some(negative), clock)?;
            builder.epsilon_with_clock(tail, accept, zero_range(), clock)?;
        }
        Ok(SequenceFragment {
            empty: min == 0,
            start,
            accept,
            leading_clock: clock,
            trailing_clock: clock,
        })
    }

    /// Lower the pass and fail arms of a concurrent assertion to Reactive
    /// action processes, with `clock` for sampled-value functions. A
    /// procedural `expect` runs its action block in the calling process
    /// instead (16.18: the block may assign the caller's automatic
    /// variables), so only its clock is recorded here.
    fn lower_assertion_actions(
        &mut self,
        inst: NodeId,
        path: &str,
        assertion: NodeId,
        kind: ConcurrentAssertionKind,
        clock: SampledClock,
    ) -> Result<(Option<String>, Option<String>), String> {
        if matches!(kind, ConcurrentAssertionKind::Expect) {
            self.expect_action_clock = Some(clock);
            return Ok((None, None));
        }
        let (if_true, if_false) = match self.kind(assertion) {
            NodeKind::Stmt(StmtKind::ConcurrentAssertion {
                if_true, if_false, ..
            }) => (*if_true, *if_false),
            other => return Err(format!("node is not a concurrent assertion: {other:?}")),
        };
        let previous_clock = self.sampled_clock.replace(clock);
        let actions = (|| {
            let pass = self.lower_assertion_action(inst, path, assertion, "pass", if_true)?;
            let fail = self.lower_assertion_action(inst, path, assertion, "fail", if_false)?;
            Ok::<_, String>((pass, fail))
        })();
        self.sampled_clock = previous_clock;
        actions
    }

    /// Take the leading clock recorded for the `expect` just registered.
    pub(super) fn take_expect_action_clock(&mut self) -> Option<SampledClock> {
        self.expect_action_clock.take()
    }

    fn lower_assertion_action(
        &mut self,
        inst: NodeId,
        path: &str,
        assertion: NodeId,
        arm: &str,
        statement: Option<NodeId>,
    ) -> Result<Option<String>, String> {
        let Some(statement) = statement else {
            return Ok(None);
        };
        let action_path = format!("{path}.assertion[{}].{arm}", assertion.index());
        let display_scope = self.assertion_display_scope.clone();
        // A checker action block reads formals' sampled values (17.3).
        let previous_sampling = std::mem::replace(
            &mut self.checker_sampling,
            self.db.checker_instance(inst).is_some(),
        );
        let mut ctx = EmitCtx::new(self, action_path.clone(), inst, "0", None, false);
        ctx.display_scope = display_scope.map(|scope| (scope, Some(assertion)));
        // Each action runs as its own spawned process (16.14.1 action blocks
        // are procedural code); timing controls suspend only that process.
        let body = ctx.lower_stmt(statement);
        ctx.cg.checker_sampling = previous_sampling;
        let body = body?;
        let mut pre_fns = std::mem::take(&mut ctx.pre_fns);
        pre_fns.extend(std::mem::take(&mut self.pending_container_pre_fns));
        let writes = self.ir_process_writes(self.collect_process_writes(statement)?);
        let name = self.new_fn_name(&action_path, "assert_action");
        self.model
            .processes
            .push(IrProcess::new_with_kind_and_writes(
                name.clone(),
                action_path,
                IrProcessKind::Synthetic,
                IrShape::RunOnce,
                writes,
                pre_fns,
                body,
                self.origin(assertion),
            ));
        self.assertion_action_procs.insert(name.clone());
        Ok(Some(name))
    }
}

fn is_sequence_local_lhs(lhs: &IrLhs) -> bool {
    match lhs {
        IrLhs::WholeRef { addr, .. } => addr.starts_with("llg_sequence_local_addr("),
        IrLhs::PackedSelect { target, .. } => is_sequence_local_lhs(target),
        _ => false,
    }
}

impl Codegen<'_> {
    /// Why `expression` has no sampled value although its operands are legal
    /// (SV 16.6.1): the contents of a queue, dynamic or associative array
    /// have no Preponed image. `None` when nothing it reads explains it.
    pub(super) fn unsampled_element_cause(expression: &IrExpr) -> Option<&'static str> {
        let mut container = false;
        crate::sim::opt::walk_expr_mut(&mut expression.clone(), &mut |part| {
            container |= matches!(part.kind(), IrExprKind::Container(_));
        });
        container.then_some(
            "llg keeps no sampled value of queue, dynamic array or associative array elements",
        )
    }

    /// The located rejection of an assertion operand with no sampled value.
    /// Container elements are named: they keep no Preponed image.
    fn unsupported_sampled_expression(
        &self,
        path: &str,
        node: NodeId,
        role: &str,
        expression: &IrExpr,
    ) -> String {
        let location = self.source_location(node);
        if let Some(violation) = self.assertion_calls_violation(expression) {
            return crate::sim::codegen::error::located(
                &location,
                format!("{violation} (assertion {role} in `{path}`)"),
            );
        }
        let detail = Self::unsampled_element_cause(expression)
            .map(|cause| format!(": {cause}"))
            .unwrap_or_default();
        crate::sim::codegen::error::located(
            &location,
            format!(
                "unsupported sampled {role} expression in concurrent assertion ({path}){detail}"
            ),
        )
    }

    /// `message`, unless a function call in `expression` breaks a 16.6 rule:
    /// then the rule it breaks.
    pub(super) fn sampled_operand_error(&self, expression: &IrExpr, message: String) -> String {
        self.assertion_calls_violation(expression)
            .unwrap_or(message)
    }

    pub(super) fn sampled_compatible(&self, expression: &IrExpr) -> bool {
        match expression.kind() {
            IrExprKind::Const(_) | IrExprKind::SigRead(_) | IrExprKind::Fill(_) => true,
            // Sequence-local reads are backed by the private attempt frame and
            // are sampled atom values just like signal reads. Other evaluator
            // locals (for example a procedural capture) must not leak into an
            // assertion's sampled expression.
            IrExprKind::LocalRead(name) if name.starts_with("llg_sequence_local_read(") => true,
            // Sequence endpoint status is set in Observed, not sampled (16.14.6);
            // endpoints are evaluated before the assertions that read them.
            IrExprKind::RuntimeQuery(
                crate::sim::ir::IrRuntimeQuery::SequenceTriggered(_)
                | crate::sim::ir::IrRuntimeQuery::SequenceMatched { .. },
            ) => true,
            IrExprKind::Bin { a, b, .. } => {
                self.sampled_compatible(a) && self.sampled_compatible(b)
            }
            IrExprKind::Un { a, .. }
            | IrExprKind::CastToPacked { a }
            | IrExprKind::Resize { a }
            | IrExprKind::Convert { a }
            | IrExprKind::ToTwoState { a }
            | IrExprKind::StreamToFixed { a, .. } => self.sampled_compatible(a),
            IrExprKind::Mux { sel, a, b }
            | IrExprKind::ArrayMux { sel, a, b, .. }
            | IrExprKind::StructMux { sel, a, b, .. } => {
                self.sampled_compatible(sel)
                    && self.sampled_compatible(a)
                    && self.sampled_compatible(b)
            }
            IrExprKind::UdpEval { inputs: parts, .. }
            | IrExprKind::Predicate { clauses: parts }
            | IrExprKind::Concat { parts }
            | IrExprKind::Replicate { parts, .. } => {
                parts.iter().all(|part| self.sampled_compatible(part))
            }
            // Pattern bindings are procedural state updates and are not sampled
            // assertion expressions. Conditional pattern support is confined to
            // executable procedural predicates.
            IrExprKind::Pattern(_) => false,
            IrExprKind::Stream { value, .. } => self.sampled_compatible(value),
            IrExprKind::Inside { value, items } => {
                self.sampled_compatible(value)
                    && items.iter().all(|item| match item {
                        crate::sim::ir::IrInsideItem::Value(value) => {
                            self.sampled_compatible(value)
                        }
                        crate::sim::ir::IrInsideItem::Range { low, high } => {
                            self.sampled_compatible(low) && self.sampled_compatible(high)
                        }
                        crate::sim::ir::IrInsideItem::OpenRange { low, high } => {
                            low.as_ref()
                                .is_none_or(|value| self.sampled_compatible(value))
                                && high
                                    .as_ref()
                                    .is_none_or(|value| self.sampled_compatible(value))
                        }
                        crate::sim::ir::IrInsideItem::Array(_)
                        | crate::sim::ir::IrInsideItem::Cells(_) => false,
                        crate::sim::ir::IrInsideItem::FixedArray { value, .. } => {
                            self.sampled_compatible(value)
                        }
                    })
            }
            IrExprKind::BitSel { base, idx } => {
                self.sampled_compatible(base) && self.sampled_compatible(idx)
            }
            IrExprKind::PartSel { base, .. } => self.sampled_compatible(base),
            IrExprKind::IdxPartSel {
                base,
                base_idx,
                width_expr,
                ..
            } => {
                self.sampled_compatible(base)
                    && self.sampled_compatible(base_idx)
                    && self.sampled_compatible(width_expr)
            }
            IrExprKind::BitStreamCast { a, .. } => self.sampled_compatible(a),
            IrExprKind::RealBin { a, b, .. } => {
                self.sampled_compatible(a) && self.sampled_compatible(b)
            }
            IrExprKind::RealUn { a, .. } | IrExprKind::CastToReal { a, .. } => {
                self.sampled_compatible(a)
            }
            // A descriptor array keeps its cells' Preponed values itself; a
            // static dense array gets an image (`mark_sampled_cell_arrays`).
            IrExprKind::ArrayRead {
                arr,
                indices,
                elem_sel,
            } => {
                let mut admitted = self.model.arrays[*arr].sampleable_cells()
                    && indices.iter().all(|index| self.sampled_compatible(index));
                elem_sel.expressions(&mut |select| admitted &= self.sampled_compatible(select));
                admitted
            }
            // A call evaluates its actuals here and its body in a private
            // read-only frame (16.6, `calls.rs`).
            IrExprKind::CallFn(call) => {
                self.assertion_call_violation(call).is_none()
                    && crate::sim::ir::callback_argument_values(&self.model, call).is_some_and(
                        |values| {
                            values
                                .into_iter()
                                .all(|value| self.sampled_compatible(value))
                        },
                    )
            }
            IrExprKind::SysFunc(function) => match &**function {
                // A history call reads its domain, whose sample expression was
                // admitted when the domain was created (including a real
                // argument's 64-bit image); only `$sampled` evaluates in place.
                crate::sim::ir::IrSysFunc::Sampled(call) => {
                    call.domain.is_some() || self.sampled_compatible(&call.argument)
                }
                // `$past` of a real decodes its domain's 64-bit image (AA-D8).
                crate::sim::ir::IrSysFunc::BitsToReal(image) => matches!(
                    image.kind(),
                    IrExprKind::SysFunc(inner) if matches!(
                        &**inner,
                        crate::sim::ir::IrSysFunc::Sampled(call) if call.domain.is_some()
                    )
                ),
                // `$countones`, `$onehot`, `$onehot0` and `$isunknown` are
                // functions of their argument's value alone, so they read the
                // sampled argument (16.5, 16.12).
                crate::sim::ir::IrSysFunc::BitQuery { arg, .. } => self.sampled_compatible(arg),
                _ => false,
            },
            _ => false,
        }
    }
}

fn flatten_clock_spec(spec: &EventSpec) -> Option<(NodeId, bool, Option<NodeId>)> {
    match spec {
        EventSpec::Edge { sig, posedge } => Some((*sig, *posedge, None)),
        EventSpec::Qualified { event, condition } => {
            let (sig, posedge, _) = flatten_clock_spec(event)?;
            Some((sig, posedge, Some(*condition)))
        }
        EventSpec::AnyChange { .. } | EventSpec::Named(_) => None,
    }
}

/// A Boolean sequence atom succeeds only when its expression is logically true.
/// Normalize before property composition: property `not X` succeeds, unlike `!X`.
fn property_truth(value: IrExpr) -> IrExpr {
    let negated = IrExpr::new(
        IrExprKind::Un {
            op: IrUnOp::LogNot,
            a: Box::new(value),
        },
        1,
        false,
        None,
    );
    let logical = IrExpr::new(
        IrExprKind::Un {
            op: IrUnOp::LogNot,
            a: Box::new(negated),
        },
        1,
        false,
        None,
    );
    IrExpr::new(
        IrExprKind::Bin {
            op: IrBinOp::CaseEq,
            a: Box::new(logical),
            b: Box::new(IrExpr::resize_to(lhs_integer_expr(1), 1, false)),
        },
        1,
        false,
        None,
    )
}

/// Add the arrays whose stored cells `part` itself reads, not counting its
/// operands, to `arrays`: an element read, a reduction over stored cells and
/// `inside` over stored cells. In a sampled context each of these reads the
/// array's Preponed cells (`fixed_cell_address` in the emitter).
fn note_cell_arrays(part: &IrExpr, arrays: &mut std::collections::BTreeSet<usize>) {
    match part.kind() {
        IrExprKind::ArrayRead { arr, .. } => {
            arrays.insert(*arr);
        }
        IrExprKind::FixedArrayReduce(reduction) => match &reduction.source {
            crate::sim::ir::IrFixedArrayReductionSource::Array(array) => {
                arrays.insert(*array);
            }
            crate::sim::ir::IrFixedArrayReductionSource::Cells(cells) => {
                arrays.insert(cells.array);
            }
            crate::sim::ir::IrFixedArrayReductionSource::Value(_) => {}
        },
        IrExprKind::Inside { items, .. } => {
            for item in items {
                if let crate::sim::ir::IrInsideItem::Cells(cells) = item {
                    arrays.insert(cells.array);
                }
            }
        }
        _ => {}
    }
}

/// Add the arrays whose cells `expression` reads to `arrays`.
pub(super) fn note_sampled_cell_reads(
    expression: &IrExpr,
    arrays: &mut std::collections::BTreeSet<usize>,
) {
    crate::sim::opt::walk_expr_mut(&mut expression.clone(), &mut |part| {
        note_cell_arrays(part, arrays);
    });
}

/// Add the functions `expression` calls to `callees`.
pub(super) fn note_sampled_callees(
    expression: &IrExpr,
    callees: &mut std::collections::BTreeSet<usize>,
) {
    crate::sim::opt::walk_expr_mut(&mut expression.clone(), &mut |part| {
        if let IrExprKind::CallFn(call) = part.kind() {
            callees.insert(call.f);
        }
    });
}

/// The arrays the bodies of `callees`, and of every function they call,
/// read. A call in a sampled value function argument or a history sample
/// reads sampled values in its body (decision AC-D1), so those arrays keep a
/// cell image; the signals such a body reads are registered where the
/// emitter renders the read (`emit_c::SampledReads`).
pub(super) fn sampled_body_arrays(
    model: &IrModel,
    callees: impl IntoIterator<Item = usize>,
) -> std::collections::BTreeSet<usize> {
    let mut arrays = std::collections::BTreeSet::new();
    let mut pending: Vec<usize> = callees.into_iter().collect();
    let mut visited = std::collections::BTreeSet::new();
    while let Some(function) = pending.pop() {
        if !visited.insert(function) {
            continue;
        }
        let mut body = model.funcs[function].body.clone();
        crate::sim::opt::walk_stmts_mut(&mut body, &mut |part| {
            note_cell_arrays(part, &mut arrays);
            if let IrExprKind::CallFn(call) = part.kind() {
                pending.push(call.f);
            }
        });
    }
    arrays
}

/// Give every static dense array whose cells a sampled expression selects a
/// Preponed cell image: the cells history domains sample, those any
/// concurrent assertion or end point reads (operands, locals, match items,
/// abort conditions), those `$sampled` arguments select (`procedural`) and
/// those read by the bodies of functions called where a body reads sampled
/// values: history domain samples, sampled value function arguments in
/// assertions and `$sampled` arguments (`procedural_callees`). A call
/// elsewhere in an assertion reads current values in its body (decision
/// AC-D1), so its arrays need no image. Generated C reads only images in
/// sampled contexts, so an array another optimization pass later stops
/// reading keeps a harmless image; no other array pays anything.
pub(super) fn mark_sampled_cell_arrays(
    model: &mut IrModel,
    procedural: &std::collections::BTreeSet<usize>,
    procedural_callees: &std::collections::BTreeSet<usize>,
) {
    let mut arrays = procedural.clone();
    let mut callees = procedural_callees.clone();
    for domain in &mut model.sampled_domains {
        crate::sim::opt::walk_expr_mut(&mut domain.sample, &mut |part| {
            note_cell_arrays(part, &mut arrays);
            if let IrExprKind::CallFn(call) = part.kind() {
                callees.insert(call.f);
            }
        });
    }
    for assertion in &mut model.assertions {
        for expression in assertion.expressions_mut() {
            crate::sim::opt::walk_expr_mut(expression, &mut |part| {
                note_cell_arrays(part, &mut arrays);
                if let IrExprKind::SysFunc(function) = &mut part.kind {
                    if let crate::sim::ir::IrSysFunc::Sampled(call) = &mut **function {
                        if !matches!(
                            call.kind,
                            crate::sim::ir::IrSampledFunc::Captured
                                | crate::sim::ir::IrSampledFunc::Queued
                        ) {
                            note_sampled_callees(&call.argument, &mut callees);
                        }
                    }
                }
            });
        }
    }
    if !callees.is_empty() {
        arrays.extend(sampled_body_arrays(model, callees));
    }
    for index in arrays {
        let array = &mut model.arrays[index];
        array.sampled_image = !array.sparse() && !array.activation;
    }
}

/// Signals a sampled expression reads (the forms [`sampled_compatible`]
/// admits), without the bodies of the functions it calls.
pub(super) fn sampled_signal_reads(
    model: &IrModel,
    expression: &IrExpr,
    reads: &mut std::collections::BTreeSet<usize>,
) {
    let mut pending = vec![expression];
    while let Some(expression) = pending.pop() {
        match expression.kind() {
            IrExprKind::SigRead(signal) => {
                reads.insert(*signal);
            }
            IrExprKind::Bin { a, b, .. } | IrExprKind::RealBin { a, b, .. } => {
                pending.extend([&**a, &**b]);
            }
            IrExprKind::Un { a, .. }
            | IrExprKind::RealUn { a, .. }
            | IrExprKind::CastToReal { a, .. }
            | IrExprKind::CastToPacked { a }
            | IrExprKind::Resize { a }
            | IrExprKind::Convert { a }
            | IrExprKind::ToTwoState { a }
            | IrExprKind::StreamToFixed { a, .. }
            | IrExprKind::BitStreamCast { a, .. } => pending.push(a),
            IrExprKind::Mux { sel, a, b }
            | IrExprKind::ArrayMux { sel, a, b, .. }
            | IrExprKind::StructMux { sel, a, b, .. } => pending.extend([&**sel, &**a, &**b]),
            IrExprKind::UdpEval { inputs: parts, .. }
            | IrExprKind::Predicate { clauses: parts }
            | IrExprKind::Concat { parts }
            | IrExprKind::Replicate { parts, .. } => pending.extend(parts.iter()),
            IrExprKind::Stream { value, .. } => pending.push(value),
            IrExprKind::Inside { value, items } => {
                pending.push(value);
                for item in items {
                    match item {
                        crate::sim::ir::IrInsideItem::Value(value)
                        | crate::sim::ir::IrInsideItem::FixedArray { value, .. } => {
                            pending.push(value)
                        }
                        crate::sim::ir::IrInsideItem::Range { low, high } => {
                            pending.extend([low, high])
                        }
                        crate::sim::ir::IrInsideItem::OpenRange { low, high } => {
                            pending.extend(low.iter().chain(high.iter()))
                        }
                        crate::sim::ir::IrInsideItem::Array(_)
                        | crate::sim::ir::IrInsideItem::Cells(_) => {}
                    }
                }
            }
            IrExprKind::BitSel { base, idx } => pending.extend([&**base, &**idx]),
            IrExprKind::PartSel { base, .. } => pending.push(base),
            IrExprKind::IdxPartSel {
                base,
                base_idx,
                width_expr,
                ..
            } => pending.extend([&**base, &**base_idx, &**width_expr]),
            IrExprKind::ArrayRead {
                indices, elem_sel, ..
            } => {
                pending.extend(indices.iter());
                elem_sel.expressions(&mut |select| sampled_signal_reads(model, select, reads));
            }
            IrExprKind::SysFunc(function) => {
                if let crate::sim::ir::IrSysFunc::Sampled(call) = &**function {
                    pending.push(&call.argument);
                }
            }
            // The actuals of a call; its body is not walked.
            IrExprKind::CallFn(call) => {
                pending.extend(
                    crate::sim::ir::callback_argument_values(model, call).unwrap_or_default(),
                );
            }
            _ => {}
        }
    }
}
