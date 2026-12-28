use super::*;

fn policy(model: &IrModel, statements: &[IrStmt]) -> super::super::frame_cells::CellEligibility {
    super::super::frame_cells::CellEligibility::analyze(
        &RCtx {
            value_backend: crate::sim::value_backend::ValueBackend::Legacy,
            model,
            effects: &crate::sim::execution::EffectSummaries::new(model),
            func: None,
            sampled: false,
            activation_label: None,
            constants: None,
            sampled_reads: &SampledReads::default(),
        },
        statements,
    )
}

fn target(name: &str) -> IrLhs {
    IrLhs::WholeRef {
        addr: format!("&{name}"),
        width: 65,
        signed: false,
        two_state: false,
        shortreal: false,
    }
}

#[test]
fn nba_and_local_waits_exclude_only_their_cells() {
    let model = numeric_model();
    let statements = vec![
        IrStmt::Assign {
            lhs: target("nba"),
            rhs: number(42, 65),
            nba: true,
        },
        IrStmt::DelayedAssign {
            lhs: target("future"),
            rhs: number(42, 65),
            ticks: IrDelay::Constant(1),
        },
        IrStmt::WaitEvents {
            specs: vec![(IrWaitSrc::Sig("event".into()), IrEdge::Any)],
            refresh: false,
            gate_at_write: false,
        },
        IrStmt::WaitAny {
            sens: vec![IrDependency::real("real_wait")],
            refresh: false,
        },
    ];
    let eligibility = policy(&model, &statements);
    for name in ["nba", "future", "event", "real_wait"] {
        assert!(!eligibility.permits(name));
    }
    assert!(eligibility.permits("private"));
}

#[test]
fn ref_and_output_call_actuals_keep_heap_identity() {
    let model = numeric_model();
    let statements = vec![IrStmt::Call(Box::new(IrCall::new(
        0,
        vec![
            IrCallArg::RefAddr {
                addr: "&reference".into(),
                lhs: Box::new(target("reference")),
                read: Box::new(number(0, 65)),
                width: 65,
                signed: false,
                two_state: false,
                const_ref: false,
                stop_unselected: None,
            },
            IrCallArg::OutAddr("&output".into()),
        ],
        IrDepth::PROC,
        Vec::new(),
        Vec::new(),
    )))];
    let eligibility = policy(&model, &statements);
    assert!(!eligibility.permits("reference"));
    assert!(!eligibility.permits("output"));
    assert!(eligibility.permits("private"));
}

#[test]
fn callbacks_captures_clocking_and_foreign_operations_fail_closed() {
    let model = numeric_model();
    let statements = [
        IrStmt::CapturedFork {
            join_kind: IrJoinKind::None,
            branches: Vec::new(),
            target: None,
        },
        IrStmt::MonitorSet {
            strobe: false,
            fmt: String::new(),
            eval: "eval".into(),
            n_args: 0,
            reads: Vec::new(),
            poll: false,
            dynamic_reads: None,
            receiver: None,
            time_args: Default::default(),
            default_radix: IrDisplayRadix::Decimal,
            scope: "tb".into(),
            descriptor: None,
        },
        IrStmt::MonitorSet {
            strobe: true,
            fmt: String::new(),
            eval: "eval".into(),
            n_args: 0,
            reads: Vec::new(),
            poll: false,
            dynamic_reads: None,
            receiver: None,
            time_args: Default::default(),
            default_radix: IrDisplayRadix::Decimal,
            scope: "tb".into(),
            descriptor: None,
        },
        IrStmt::ClockingCycleWait {
            count: number(1, 65),
            specs: Vec::new(),
        },
        IrStmt::ClockingDrive {
            lhs: target("clocking"),
            rhs: number(0, 65),
            ticks: IrDelay::Constant(0),
            specs: Vec::new(),
            cycles: None,
        },
        IrStmt::VpiCall {
            site: 0,
            name: "$foreign".into(),
            args: Vec::new(),
        },
        IrStmt::Force {
            lhs: target("forced"),
            value: Box::new(number(0, 65)),
            eval: "eval".into(),
            reads: Vec::new(),
            dependencies: Vec::new(),
        },
    ];
    for statement in statements {
        assert!(!policy(&model, &[statement]).permits("private"));
    }
}

#[test]
fn unknown_expression_cannot_silently_admit_a_cell() {
    let model = numeric_model();
    let statements = [IrStmt::Return {
        value: Some(Box::new(IrExpr::new(
            IrExprKind::Verbatim {
                code: "opaque".into(),
                width: 65,
                signed: false,
            },
            65,
            false,
            None,
        ))),
    }];
    assert!(!policy(&model, &statements).permits("private"));
}

// A delay line's `for (int i ...)` reads an array element per iteration: the
// element read takes no address of a local, so the loop variable keeps its
// cell; a local read in an index or element select stays an operand.
#[test]
fn array_element_reads_keep_their_locals_cells() {
    let model = numeric_model();
    let local = |name: &str| IrExpr::new(IrExprKind::LocalRead(name.into()), 32, false, None);
    let element = IrExpr::new(
        IrExprKind::ArrayRead {
            arr: 0,
            indices: vec![local("i")],
            elem_sel: IrElemSel::Bit(Box::new(local("bit"))),
        },
        1,
        false,
        None,
    );
    let statements = [IrStmt::Assign {
        lhs: target("result"),
        rhs: element,
        nba: false,
    }];
    let eligibility = policy(&model, &statements);
    for name in ["i", "bit", "result"] {
        assert!(eligibility.permits(name), "{name}");
    }
}

#[test]
fn even_pure_dpi_and_spawning_callees_are_unproven() {
    let mut model = numeric_model();
    let call = IrStmt::Call(Box::new(IrCall::new(
        0,
        vec![IrCallArg::Val(number(1, 65))],
        IrDepth::PROC,
        Vec::new(),
        Vec::new(),
    )));
    assert!(policy(&model, std::slice::from_ref(&call)).permits("private"));
    model.funcs[0].dpi = Some(IrDpiImport::new(
        "foreign".into(),
        false,
        true,
        vec![crate::sim::ir::IrDpiType::Vector {
            width: 65,
            logic: true,
        }],
        None,
    ));
    assert!(!policy(&model, std::slice::from_ref(&call)).permits("private"));
    model.funcs[0].dpi = None;
    model.funcs[0].body.push(IrStmt::Fork {
        join_kind: IrJoinKind::None,
        branches: Vec::new(),
        target: None,
    });
    assert!(!policy(&model, &[call]).permits("private"));
}

#[test]
fn context_free_wait_evaluators_exclude_their_typed_reads_only() {
    let mut model = numeric_model();
    model.processes[0].pre_fns.push(IrPreFn::MonEval {
        c_name: "wait_eval".into(),
        args: vec![IrExpr::new(
            IrExprKind::LocalRead("observed".into()),
            65,
            false,
            None,
        )],
        context: None,
        item: false,
        real_item: false,
    });
    let statement = IrStmt::WaitEvents {
        specs: vec![(
            IrWaitSrc::Evaluated {
                eval: "wait_eval".into(),
                condition: None,
                reads: Vec::new(),
            },
            IrEdge::Any,
        )],
        refresh: false,
        gate_at_write: false,
    };
    let eligibility = policy(&model, std::slice::from_ref(&statement));
    assert!(!eligibility.permits("observed"));
    assert!(eligibility.permits("private"));
    if let IrPreFn::MonEval { context, .. } = model.processes[0].pre_fns.last_mut().unwrap() {
        *context = Some(IrEventContext::new(FrameId::new(0), Vec::new()));
    }
    assert!(!policy(&model, &[statement]).permits("private"));
}

fn declare(name: &str) -> IrStmt {
    IrStmt::DeclLocal {
        name: name.into(),
        width: 65,
        signed: false,
        init: None,
        two_state: false,
    }
}

fn unproven_form() -> IrStmt {
    IrStmt::VpiCall {
        site: 0,
        name: "$foreign".into(),
        args: Vec::new(),
    }
}

/// The admission of the declaration `statement` under `eligibility`.
fn admits(
    eligibility: &super::super::frame_cells::CellEligibility,
    name: &str,
    statement: &IrStmt,
) -> bool {
    eligibility.admits(name, super::super::frame_cells::declaration_id(statement))
}

// An unproven form excludes the locals of the scopes that hold it, not those
// of sibling, nested or enclosing-but-disjoint blocks; `permits`, the rule
// for locals without a declaration statement, stays procedure-wide.
#[test]
fn unproven_forms_exclude_only_the_locals_of_their_scopes() {
    let model = numeric_model();
    let statements = vec![
        declare("outer"),
        IrStmt::Block(vec![declare("a"), unproven_form()]),
        IrStmt::Block(vec![declare("b"), IrStmt::Block(vec![declare("nested")])]),
        IrStmt::If {
            cond: number(1, 65),
            then_: vec![declare("then_local"), unproven_form()],
            els: Some(vec![declare("else_local")]),
            check: IrUniquePriorityCheck::None,
        },
    ];
    let eligibility = policy(&model, &statements);
    let IrStmt::Block(first) = &statements[1] else {
        unreachable!()
    };
    let IrStmt::Block(second) = &statements[2] else {
        unreachable!()
    };
    let IrStmt::Block(nested) = &second[1] else {
        unreachable!()
    };
    let IrStmt::If { then_, els, .. } = &statements[3] else {
        unreachable!()
    };
    let els = els.as_ref().unwrap();
    assert!(!admits(&eligibility, "outer", &statements[0]));
    assert!(!admits(&eligibility, "a", &first[0]));
    assert!(admits(&eligibility, "b", &second[0]));
    assert!(admits(&eligibility, "nested", &nested[0]));
    assert!(!admits(&eligibility, "then_local", &then_[0]));
    assert!(admits(&eligibility, "else_local", &els[0]));
    assert!(!eligibility.permits("b"));
}

// A loop variable's scope is the whole loop: an unproven form in the body
// excludes it, one after the loop does not; a name a proven form retains
// stays excluded everywhere; a declaration the proof never reached (inside
// an unproven form) is not admitted.
#[test]
fn loop_variables_retained_names_and_unreached_declarations() {
    let model = numeric_model();
    let for_loop = |body: Vec<IrStmt>| IrStmt::For {
        init: vec![declare("k")],
        cond: number(1, 65),
        incr: Vec::new(),
        body,
    };
    let statements = vec![
        for_loop(vec![declare("t"), unproven_form()]),
        for_loop(vec![
            declare("u"),
            IrStmt::Assign {
                lhs: target("u"),
                rhs: number(1, 65),
                nba: true,
            },
        ]),
        unproven_form(),
    ];
    let eligibility = policy(&model, &statements);
    let (
        IrStmt::For {
            init: first,
            body: first_body,
            ..
        },
        IrStmt::For {
            init: second,
            body: second_body,
            ..
        },
    ) = (&statements[0], &statements[1])
    else {
        unreachable!()
    };
    assert!(!admits(&eligibility, "k", &first[0]));
    assert!(!admits(&eligibility, "t", &first_body[0]));
    assert!(admits(&eligibility, "k", &second[0]));
    assert!(!admits(&eligibility, "u", &second_body[0]));
    let unreached = declare("k");
    assert!(!admits(&eligibility, "k", &unreached));
}

// A procedure without unproven forms admits by name, as `permits` does,
// also a declaration the proof did not reach.
#[test]
fn proven_procedures_admit_every_declaration_by_name() {
    let model = numeric_model();
    let statements = vec![IrStmt::Block(vec![declare("a")])];
    let eligibility = policy(&model, &statements);
    assert!(eligibility.permits("a"));
    assert!(admits(&eligibility, "a", &declare("a")));
}
