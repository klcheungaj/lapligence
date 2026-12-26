//! The plain functions that only clock domain and combinational members run.
//!
//! A member's body runs only in the Active region: a domain turn or a settle
//! pass (`rt/scheduler/domains.c`, `combinational.c`, decisions T1-D15 and
//! T1-D16). So does a function that only members' bodies and other such
//! functions call. A plain function (no task, method, dispatch target,
//! interface method, DPI import or export) is one unless another body reaches
//! it: a process that is no member, a helper (`IrProcess::pre_fns`,
//! `IrFunc::pre_fns`), a function that is not plain, or a table whose
//! expressions generated code evaluates (the list
//! `opt::passes::traversal::walk_model_exprs_mut` walks). A function nothing
//! calls is one too, so the instances of a shared body keep one text. The walk
//! enters each callee body once, so the census is linear in the model. The
//! emitter stores such a function's unobserved local cells in line
//! (`emit_c::owned::Frame::active_locals`).

use std::collections::HashSet;

use super::{
    collect_effects, collect_expression_effects, collect_lhs_expression_effects,
    collect_string_effects, CallVisits, Callees, ClockDomains, CombinationalOrder, EffectSet,
    ExecutionProcess,
};
use crate::sim::ir::{
    IrDisplayArg, IrExpr, IrInitStep, IrInitTarget, IrModel, IrPreFn, IrRedriveAction, IrStmt,
    VirtualDispatch,
};

/// Which functions only members run, by function index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberFunctions {
    functions: Vec<bool>,
}

impl MemberFunctions {
    /// Whether only member bodies and other such functions call `function`.
    pub fn contains(&self, function: usize) -> bool {
        self.functions.get(function).copied().unwrap_or(false)
    }

    pub(super) fn of(
        ir: &IrModel,
        processes: &[ExecutionProcess],
        domains: &ClockDomains,
        combinational: &CombinationalOrder,
    ) -> Self {
        let member = |process: &ExecutionProcess| {
            domains.is_member(process) || combinational.evaluation(ir, process).is_some()
        };
        if !processes.iter().any(member) {
            return Self {
                functions: vec![false; ir.funcs.len()],
            };
        }
        let interface_methods = ir
            .virtual_interfaces
            .iter()
            .flat_map(|interface| &interface.methods)
            .flat_map(|method| method.instances.iter().flatten().copied())
            .collect::<HashSet<_>>();
        let mut functions = ir
            .funcs
            .iter()
            .enumerate()
            .map(|(index, function)| {
                !interface_methods.contains(&index)
                    && !function.is_task
                    && function.virtual_slot.is_none()
                    && function.receiver_class.is_none()
                    && function.dpi_import().is_none()
                    && function.dpi_export().is_none()
            })
            .collect::<Vec<_>>();
        let dispatch = VirtualDispatch::new(ir);
        let mut others = Walk::new(ir, &dispatch);
        for process in processes.iter().filter(|process| !member(process)) {
            for block in &process.blocks {
                others.statements(&block.operations);
            }
        }
        for (index, function) in ir.funcs.iter().enumerate() {
            if !functions[index] {
                others.statements(&function.body);
            }
            for local in &function.locals {
                if let Some(initial) = &local.initial {
                    others.expression(initial);
                }
            }
            for helper in &function.pre_fns {
                others.helper(helper);
            }
        }
        for helper in ir.processes.iter().flat_map(|process| &process.pre_fns) {
            others.helper(helper);
        }
        others.model_tables();
        for function in others.into_entered() {
            functions[function] = false;
        }
        Self { functions }
    }
}

/// One reachability walk: every function a set of bodies can enter.
struct Walk<'a> {
    ir: &'a IrModel,
    visits: CallVisits<'a>,
}

impl<'a> Walk<'a> {
    fn new(ir: &'a IrModel, dispatch: &'a VirtualDispatch) -> Self {
        Self {
            ir,
            visits: CallVisits::new(Callees::Entered {
                dispatch,
                slots: HashSet::new(),
                functions: HashSet::new(),
                pending: Vec::new(),
                draining: false,
            }),
        }
    }

    fn into_entered(self) -> HashSet<usize> {
        match self.visits.callees {
            Callees::Entered { functions, .. } => functions,
            Callees::Summarized(_) | Callees::Recorded { .. } => HashSet::new(),
        }
    }

    fn statements(&mut self, statements: &[IrStmt]) {
        collect_effects(
            self.ir,
            statements,
            &mut EffectSet::default(),
            &mut self.visits,
        );
    }

    fn expression(&mut self, expression: &IrExpr) {
        collect_expression_effects(
            self.ir,
            expression,
            &mut EffectSet::default(),
            &mut self.visits,
        );
    }

    fn display(&mut self, argument: &IrDisplayArg) {
        match argument {
            IrDisplayArg::Packed(expression)
            | IrDisplayArg::Real(expression)
            | IrDisplayArg::Strength(expression) => self.expression(expression),
            IrDisplayArg::String(value) | IrDisplayArg::Text(value) => {
                collect_string_effects(self.ir, value, &mut EffectSet::default(), &mut self.visits)
            }
        }
    }

    fn helper(&mut self, helper: &IrPreFn) {
        match helper {
            IrPreFn::Branch { body, .. } => self.statements(body),
            IrPreFn::CapturedBranch { captures, body, .. }
            | IrPreFn::DeferredAssertion { captures, body, .. } => {
                for capture in captures {
                    self.expression(capture.initial());
                }
                self.statements(body);
            }
            IrPreFn::MonEval { args, context, .. } => {
                for argument in args {
                    self.expression(argument);
                }
                for capture in context.iter().flat_map(|context| context.captures()) {
                    self.expression(capture.initial());
                }
            }
            IrPreFn::EventAssign {
                captures, lhs, rhs, ..
            } => {
                for capture in captures {
                    self.expression(capture.initial());
                }
                collect_lhs_expression_effects(
                    self.ir,
                    lhs,
                    &mut EffectSet::default(),
                    &mut self.visits,
                );
                self.expression(rhs);
            }
            IrPreFn::DisplayEval { args, prelude, .. } => {
                self.statements(prelude);
                for argument in args {
                    self.display(argument);
                }
            }
            IrPreFn::MonitorReads { .. } => {}
            IrPreFn::RealEval { value, context, .. } => {
                self.expression(value);
                for capture in context.iter().flat_map(|context| context.captures()) {
                    self.expression(capture.initial());
                }
            }
            IrPreFn::ForceEval { value, .. } => self.expression(value),
        }
    }

    /// The tables besides processes and functions that hold expressions or
    /// statements generated code evaluates.
    fn model_tables(&mut self) {
        let ir = self.ir;
        for access in &ir.native_accesses {
            access
                .receiver
                .expressions(&mut |expression| self.expression(expression));
        }
        for allocation in &ir.class_allocations {
            self.statements(&allocation.body);
        }
        for redrive in &ir.redrives {
            if let IrRedriveAction::Evaluate(body) = &redrive.action {
                self.statements(body);
            }
        }
        for step in &ir.init_steps {
            match step {
                IrInitStep::Initialize(initialization) => {
                    if let IrInitTarget::Fixed(lhs) = &initialization.target {
                        collect_lhs_expression_effects(
                            ir,
                            lhs,
                            &mut EffectSet::default(),
                            &mut self.visits,
                        );
                    }
                    self.expression(&initialization.value);
                }
                IrInitStep::Execute { body, .. } => self.statements(std::slice::from_ref(body)),
                _ => {}
            }
        }
        for assertion in ir.assertions() {
            let sequences = assertion
                .antecedent_sequence()
                .into_iter()
                .chain(assertion.consequent_sequence())
                .chain(
                    assertion
                        .property()
                        .into_iter()
                        .flat_map(|property| property.sequences()),
                );
            for expression in assertion
                .abort_condition()
                .into_iter()
                .chain(assertion.antecedent())
                .chain(assertion.consequent())
                .chain(
                    assertion
                        .property()
                        .into_iter()
                        .flat_map(|property| property.atoms()),
                )
            {
                self.expression(expression);
            }
            for sequence in sequences {
                for expression in sequence
                    .atoms
                    .iter()
                    .chain(&sequence.match_items)
                    .chain(&sequence.initializers)
                {
                    self.expression(expression);
                }
            }
        }
        for clock in &ir.sampled_clocks {
            if let Some(gate) = &clock.gate {
                self.expression(gate);
            }
        }
        for domain in &ir.sampled_domains {
            self.expression(&domain.sample);
        }
        for set in &ir.module_paths {
            for condition in &set.conditions {
                self.expression(condition);
            }
        }
        for set in &ir.timing_checks {
            for condition in &set.conditions {
                self.expression(condition);
            }
        }
    }
}
