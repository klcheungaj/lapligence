//! Function calls in concurrent assertion expressions (IEEE 1800-2009 16.6).
//!
//! 16.6: "Functions that appear in expressions shall not contain output or
//! ref arguments (const ref is allowed)" and "shall be automatic (or preserve
//! no state information) and have no side effects". A call is evaluated by
//! the assertion callback itself: its body runs inline in a private
//! read-only frame, and both its actuals and the variables its body reads
//! take their sampled values (current ones in a disable condition or clock
//! gate; decision AC-D1). The checks are those of that frame
//! (`ir::callback_call_blocker`, `ir::callback_safe_statements`) plus the
//! effects emission alone would find, worded as the 16.6 rule each enforces.

use super::*;
use crate::sim::ir::{CallbackBlocker, CallbackEffect, IrCallExpr, CALLBACK_CALL_DEPTH};

/// The rule an illegal call breaks, quoted in its diagnostic.
const RULE: &str = "IEEE 1800-2009 16.6: a function in an assertion expression has only input \
                    and const ref formals, is automatic or preserves no state, and has no side \
                    effects";

/// A call that breaks a 16.6 rule.
fn illegal(name: &str, why: &str) -> String {
    format!("illegal call of `{name}` in a concurrent assertion: {why} ({RULE})")
}

/// A call llg does not evaluate in an assertion.
fn unsupported(name: &str, why: &str) -> String {
    format!("calling `{name}` in a concurrent assertion is not supported: {why}")
}

impl Codegen<'_> {
    /// Why `call` cannot be evaluated in a concurrent assertion expression:
    /// the callee or a function it calls breaks a 16.6 rule or has a form
    /// llg does not inline. `None` when it can.
    pub(super) fn assertion_call_violation(&self, call: &IrCallExpr) -> Option<String> {
        self.assertion_callee_violation(call, &mut Vec::new())
    }

    /// The first violation found in `expression`'s calls, if any.
    pub(in super::super) fn assertion_calls_violation(
        &self,
        expression: &IrExpr,
    ) -> Option<String> {
        let mut violation = None;
        crate::sim::opt::walk_expr_mut(&mut expression.clone(), &mut |part| {
            if violation.is_none() {
                if let IrExprKind::CallFn(call) = part.kind() {
                    violation = self.assertion_call_violation(call);
                }
            }
        });
        violation
    }

    /// `active` holds the functions whose bodies enclose this call.
    fn assertion_callee_violation(
        &self,
        call: &IrCallExpr,
        active: &mut Vec<usize>,
    ) -> Option<String> {
        let name = self.assertion_callee_name(call.f);
        // The frame inlines every nested call, so recursion cannot end.
        if active.len() >= CALLBACK_CALL_DEPTH || active.contains(&call.f) {
            return Some(unsupported(
                &name,
                &format!(
                    "llg inlines assertion function calls, and these recurse or nest deeper \
                     than {CALLBACK_CALL_DEPTH}"
                ),
            ));
        }
        if let Some(blocker) = crate::sim::ir::callback_call_blocker(&self.model, call) {
            return Some(self.assertion_blocker_text(&name, call.f, blocker));
        }
        let function = &self.model.funcs[call.f];
        let result = function.return_signal;
        let mut body = crate::sim::ir::callback_body(function);
        if let Err(effect) = crate::sim::ir::callback_safe_statements(&body, result) {
            return Some(self.assertion_effect_text(&name, effect));
        }
        // Effects inside expressions, which the statement walk does not open.
        active.push(call.f);
        let mut violation = None;
        crate::sim::opt::walk_stmts_mut(&mut body, &mut |part| {
            if violation.is_some() {
                return;
            }
            violation = match part.kind() {
                IrExprKind::CallFn(inner) => self.assertion_callee_violation(inner, active),
                IrExprKind::Mutation(mutation)
                    if !crate::sim::ir::private_callback_target(&mutation.lhs, result) =>
                {
                    Some(self.assertion_effect_text(
                        &name,
                        CallbackEffect::VisibleMutation {
                            signal: crate::sim::ir::lhs_signal(&mutation.lhs),
                        },
                    ))
                }
                // The body reads sampled values (AC-D1); these keep none.
                IrExprKind::Container(_) => Some(unsupported(
                    &name,
                    "its body reads a queue, dynamic array or associative array, of which llg \
                     keeps no sampled value",
                )),
                IrExprKind::ObjectQuery(_) => Some(unsupported(
                    &name,
                    "its body reads class objects, of which llg keeps no sampled value",
                )),
                IrExprKind::SysFunc(function) if function.read_only_callback_effect() => {
                    Some(illegal(
                        &name,
                        "it calls a system function that consumes random state or changes \
                         simulation state, a side effect",
                    ))
                }
                _ => None,
            };
        });
        active.pop();
        violation
    }

    /// The source name of model function `f`.
    fn assertion_callee_name(&self, f: usize) -> String {
        if let Some(name) = &self.model.funcs[f].diagnostic_name {
            return name.clone();
        }
        self.assertion_callee_node(f)
            .map(|node| self.node(node).name.clone())
            .unwrap_or_else(|| self.model.funcs[f].c_name.clone())
    }

    /// The declaration of model function `f`. Only diagnostics look it up.
    fn assertion_callee_node(&self, f: usize) -> Option<NodeId> {
        self.func_meta
            .iter()
            .filter(|(_, meta)| meta.ir == f)
            .map(|(node, _)| *node)
            .min_by_key(|node| node.index())
    }

    /// The static variables declared in model function `f`'s body, quoted.
    fn assertion_static_variables(&self, f: usize) -> Vec<String> {
        let mut variables = Vec::new();
        let mut pending: Vec<NodeId> = self
            .assertion_callee_node(f)
            .and_then(|node| self.func_body(node))
            .into_iter()
            .collect();
        while let Some(node) = pending.pop() {
            pending.extend(self.node(node).children.iter().copied());
            if matches!(
                self.kind(node),
                NodeKind::Var { .. } | NodeKind::Array { .. }
            ) && self.db.variable_lifetime(node) == VariableLifetime::Static
            {
                variables.push((node.index(), format!("`{}`", self.node(node).name)));
            }
        }
        variables.sort_unstable();
        variables.into_iter().map(|(_, name)| name).collect()
    }

    fn assertion_blocker_text(&self, name: &str, f: usize, blocker: CallbackBlocker) -> String {
        let formal = |index: usize| {
            self.assertion_callee_node(f)
                .and_then(|node| self.func_meta.get(&node))
                .filter(|meta| meta.formals.len() == self.model.funcs[f].formals.len())
                .and_then(|meta| meta.formals.get(index))
                .map(|(formal, _)| format!(" `{}`", self.node(*formal).name))
                .unwrap_or_default()
        };
        match blocker {
            CallbackBlocker::WritableFormal(index) => {
                let kind = if self.model.funcs[f].formals[index].is_ref() {
                    "a ref"
                } else {
                    "an output or inout"
                };
                illegal(name, &format!("it has {kind} formal{}", formal(index)))
            }
            CallbackBlocker::StaticResult | CallbackBlocker::StaticVariables => {
                match self.assertion_static_variables(f).as_slice() {
                    [] => illegal(
                        name,
                        "the static function reads its result or does not set it on every \
                         path, so it keeps state between calls",
                    ),
                    variables => unsupported(
                        name,
                        &format!(
                            "the static function has static variables ({}), which keep their \
                             values between calls, and llg cannot show that it preserves no \
                             state (IEEE 1800-2009 16.6 requires an automatic function or one \
                             that preserves no state); declare the function `automatic`",
                            variables.join(", ")
                        ),
                    ),
                }
            }
            CallbackBlocker::UnsupportedFormal(index) => unsupported(
                name,
                &format!(
                    "llg does not bind its string, chandle, event or container formal{}",
                    formal(index)
                ),
            ),
            CallbackBlocker::Foreign => {
                unsupported(name, "llg does not evaluate DPI-C imports there")
            }
            CallbackBlocker::ClassMethod => unsupported(
                name,
                "llg does not evaluate class methods called through an object there",
            ),
            CallbackBlocker::NativeResult => illegal(
                name,
                "it returns a string or chandle, which IEEE 1800-2009 16.6.1 and 16.6.2 exclude \
                 from assertion expressions",
            ),
            CallbackBlocker::NestedHelpers => {
                unsupported(name, "llg does not inline its nested helper bodies")
            }
            CallbackBlocker::NoResult => illegal(
                name,
                "it returns no value, and IEEE 1800-2009 16.6.2 admits only function calls \
                 returning values",
            ),
        }
    }

    fn assertion_effect_text(&self, name: &str, effect: CallbackEffect) -> String {
        match effect {
            CallbackEffect::VisibleWrite { signal }
            | CallbackEffect::VisibleMutation { signal } => {
                let target = signal
                    .map(|signal| format!(" `{}`", self.signal_label(signal)))
                    .unwrap_or_default();
                illegal(
                    name,
                    &format!(
                        "it writes{target}, which is not one of its automatic variables (a side \
                         effect or kept state)"
                    ),
                )
            }
            CallbackEffect::Nonblocking => {
                illegal(name, "it makes a nonblocking assignment, a side effect")
            }
            CallbackEffect::Output => {
                illegal(name, "it calls a display or severity task, a side effect")
            }
            CallbackEffect::ConsumesTime => {
                illegal(name, "it waits or consumes simulation time, a side effect")
            }
            CallbackEffect::PatternBinding
            | CallbackEffect::StatementSequence
            | CallbackEffect::Other => unsupported(
                name,
                &format!(
                    "llg evaluates only bodies of assignments to automatic variables, \
                     conditionals, loops, case and return statements there ({})",
                    effect.reason()
                ),
            ),
        }
    }
}
