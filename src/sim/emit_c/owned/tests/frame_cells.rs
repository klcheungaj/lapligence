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
