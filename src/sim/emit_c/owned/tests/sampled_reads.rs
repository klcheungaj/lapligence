//! The Preponed snapshot holds exactly the signals rendered code reads
//! through it (`SampledReads`): each reader kind records what it reads
//! sampled and nothing it reads current, and the model registers the record.
use super::*;
use crate::sim::emit_c::model::render_with_sharing_threshold;
use crate::sim::ir::{IrSampledClock, IrSampledClockKind, IrSampledDomain};

fn packed(name: &str, width: u32) -> IrSignal {
    IrSignal::new(
        name.to_owned(),
        None,
        IrType::Packed {
            width,
            signed: false,
            two_state: false,
        },
        None,
    )
    .unwrap()
}

fn read(signal: usize, width: u32) -> IrExpr {
    IrExpr::new(IrExprKind::SigRead(signal), width, false, None)
}

fn call(function: usize, width: u32) -> IrExpr {
    IrExpr::new(
        IrExprKind::CallFn(Box::new(IrCallExpr::new(
            function,
            Vec::new(),
            IrDepth::PROC,
            false,
        ))),
        width,
        false,
        None,
    )
}

fn sampled(kind: IrSampledFunc, argument: IrExpr, domain: Option<usize>) -> IrExpr {
    let width = argument.width;
    IrExpr::new(
        IrExprKind::SysFunc(Box::new(IrSysFunc::Sampled(IrSampledCall::new(
            kind,
            argument,
            domain,
            u64::from(domain.is_some()),
        )))),
        width,
        false,
        None,
    )
}

/// A function of no arguments returning signal `signal`.
fn reader(name: &str, signal: usize) -> IrFunc {
    IrFunc::new(
        name.to_owned(),
        Some(IrType::Packed {
            width: 8,
            signed: false,
            two_state: false,
        }),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![IrStmt::Return {
            value: Some(Box::new(read(signal, 8))),
        }],
    )
}

/// The signals a frame in `ctx` records while rendering `expression`.
fn recorded(model: &IrModel, sampled: bool, expression: &IrExpr) -> Vec<usize> {
    let reads = SampledReads::default();
    let ctx = RCtx {
        value_backend: crate::sim::value_backend::ValueBackend::Legacy,
        model,
        effects: &crate::sim::execution::EffectSummaries::new(model),
        func: None,
        sampled,
        activation_label: None,
        constants: None,
        sampled_reads: &reads,
    };
    let mut frame = Frame::new(&ctx);
    let value = frame.expression(expression).unwrap();
    frame.discard(value);
    reads.signals()
}

/// Signals: 0 `G_a`, 1 `G_b`, 2 `G_c`, 3 the real `D_r`, 4 `G_d`.
/// Functions: 0 reads `G_c`, 1 calls function 0.
fn reader_model() -> IrModel {
    let mut model = IrModel::new("sampled_reads".to_owned(), 1).unwrap();
    for name in ["G_a", "G_b", "G_c"] {
        model.signals.push(packed(name, 8));
    }
    model.signals.push(
        IrSignal::new(
            "D_r".to_owned(),
            None,
            IrType::Real { shortreal: false },
            None,
        )
        .unwrap(),
    );
    model.signals.push(packed("G_d", 8));
    model.funcs.push(reader("f_c", 2));
    let mut nested = reader("f_nested", 2);
    nested.body = vec![IrStmt::Return {
        value: Some(Box::new(call(0, 8))),
    }];
    model.funcs.push(nested);
    model
}

#[test]
fn sampled_contexts_record_their_operands_and_current_contexts_nothing() {
    let model = reader_model();
    let sum = add(read(0, 8), read(1, 8), 8);
    // An assertion predicate, sequence atom or history sample.
    assert_eq!(recorded(&model, true, &sum), vec![0, 1]);
    // A clock gate, an asynchronous abort, ordinary procedural code.
    assert!(recorded(&model, false, &sum).is_empty());
    // A real keeps its own numeric snapshot.
    assert_eq!(recorded(&model, true, &read(3, 0)), vec![3]);
    // A procedural `$sampled` (16.9.3) reads its argument sampled.
    let procedural = add(
        sampled(IrSampledFunc::Sampled, read(1, 8), None),
        read(4, 8),
        8,
    );
    assert_eq!(recorded(&model, false, &procedural), vec![1]);
}

#[test]
fn sampled_operands_are_read_in_place_from_their_images() {
    let model = reader_model();
    let reads = SampledReads::default();
    let ctx = RCtx {
        value_backend: crate::sim::value_backend::ValueBackend::Legacy,
        model: &model,
        effects: &crate::sim::execution::EffectSummaries::new(&model),
        func: None,
        sampled: true,
        activation_label: None,
        constants: None,
        sampled_reads: &reads,
    };
    let mut frame = Frame::new(&ctx);
    // A lazy operand of a native tree is a plain leaf too: `a != 0 && b`.
    let nonzero = IrExpr::new(
        IrExprKind::Un {
            op: IrUnOp::RedOr,
            a: Box::new(read(0, 8)),
        },
        1,
        false,
        None,
    );
    let both = IrExpr::new(
        IrExprKind::Bin {
            op: IrBinOp::LogAnd,
            a: Box::new(nonzero),
            b: Box::new(read(1, 8)),
        },
        1,
        false,
        None,
    );
    let value = frame.expression(&both).unwrap();
    frame.discard(value);
    let body = frame.body();
    assert!(body.contains("LLG_NV_A(llg_sampled_0, 8, 0)"), "{body}");
    assert!(body.contains("llg_sampled_1"), "{body}");
    assert!(
        !body.contains("sv4_copy") && !body.contains("sv4_clone"),
        "{body}"
    );
    assert_eq!(reads.signals(), vec![0, 1]);
}

#[test]
fn call_bodies_record_only_where_they_read_sampled_values() {
    let model = reader_model();
    // A call elsewhere in an assertion reads current values in its body
    // (decision AC-D1): only its actuals are sampled.
    assert!(recorded(&model, true, &call(1, 8)).is_empty());
    // In a sampled value function argument the body, and every body it
    // calls, reads sampled values.
    let argument = sampled(IrSampledFunc::Sampled, call(1, 8), None);
    assert_eq!(recorded(&model, false, &argument), vec![2]);
}

#[test]
fn active_free_checker_variables_are_read_current_and_not_recorded() {
    let mut model = reader_model();
    model.free_variables = vec![1];
    let sum = add(read(0, 8), read(1, 8), 8);
    assert_eq!(recorded(&model, true, &sum), vec![0]);
}

#[test]
fn a_run_time_select_among_signals_records_every_signal_it_can_select() {
    // A scalarized unpacked array read at a run-time index selects one of
    // its element signals: each of them is a possible read, so each keeps a
    // snapshot (the superset of a statically unbounded site).
    let model = reader_model();
    let select = IrExpr::new(
        IrExprKind::Mux {
            sel: Box::new(read(4, 1)),
            a: Box::new(read(0, 8)),
            b: Box::new(IrExpr::new(
                IrExprKind::Mux {
                    sel: Box::new(read(4, 1)),
                    a: Box::new(read(1, 8)),
                    b: Box::new(read(2, 8)),
                },
                8,
                false,
                None,
            )),
        },
        8,
        false,
        None,
    );
    assert_eq!(recorded(&model, true, &select), vec![0, 1, 2, 4]);
}

/// Signals: 0 `G_clk`, 1 `G_a` (assertion operand), 2 `G_b` (read by the
/// history sample's function body), 3 `G_c` (read only by the body of a
/// function the assertion calls), 4 `G_d` (asynchronous abort), 5 `G_u`
/// (read only by ordinary code), 6 `D_r` (procedural `$sampled`).
fn assertion_model() -> ExecutionModel {
    let mut model = IrModel::new("sampled_registrations".to_owned(), 1).unwrap();
    for name in ["G_clk", "G_a", "G_b", "G_c", "G_d", "G_u"] {
        model
            .signals
            .push(packed(name, if name == "G_clk" { 1 } else { 8 }));
    }
    model.signals.push(
        IrSignal::new(
            "D_r".to_owned(),
            None,
            IrType::Real { shortreal: false },
            None,
        )
        .unwrap(),
    );
    model.funcs.push(reader("f_b", 2));
    model.funcs.push(reader("f_c", 3));
    model.sampled_clocks.push(IrSampledClock::new(
        IrSampledClockKind::Edge {
            signal: 0,
            posedge: true,
        },
        None,
    ));
    model
        .sampled_domains
        .push(IrSampledDomain::new(0, call(0, 8), 1));
    model.assertions.push(
        IrAssertion::new(
            1,
            "tb".to_owned(),
            "a".to_owned(),
            "tb:1".to_owned(),
            IrConcurrentAssertionKind::Assert,
            0,
            true,
            None,
            Some(add(read(1, 8), call(1, 8), 8)),
            sampled(IrSampledFunc::Past, call(0, 8), Some(0)),
            true,
            None,
            None,
        )
        .with_abort_control(read(4, 8), true, false),
    );
    let print = |argument: IrExpr| IrStmt::Display {
        fmt: "\"%0d\"".to_owned(),
        args: vec![(argument, false)],
        newline: true,
        default_radix: IrDisplayRadix::Decimal,
    };
    model.processes.push(IrProcess::new(
        "p_print".to_owned(),
        "tb".to_owned(),
        IrShape::RunOnce,
        Vec::new(),
        vec![
            print(read(5, 8)),
            print(sampled(IrSampledFunc::Sampled, read(6, 0), None)),
        ],
    ));
    model.spawns.push("p_print".to_owned());
    ExecutionModel::lower(model).unwrap()
}

#[test]
fn the_model_registers_exactly_the_recorded_snapshots() {
    let source = render_with_sharing_threshold(&assertion_model(), 4).unwrap();
    let registrations = source
        .lines()
        .filter(|line| {
            line.contains("llg_sampled_register_value(")
                || line.contains("llg_sampled_register_real(")
        })
        .map(str::trim)
        .collect::<Vec<_>>();
    assert_eq!(
        registrations,
        vec![
            "llg_sampled_1 = llg_sampled_register_value(&G_a);",
            "llg_sampled_2 = llg_sampled_register_value(&G_b);",
            "llg_sampled_6 = llg_sampled_register_real(&D_r);",
        ],
        "{source}"
    );
    // Reads go through the pointers the registrations set, declared before
    // every body; none looks the record up by address.
    for declaration in [
        "static const sv4_t* llg_sampled_1;",
        "static const sv4_t* llg_sampled_2;",
        "static const double* llg_sampled_6;",
    ] {
        let at = source.find(declaration).expect(declaration);
        assert!(at < source.find("llg_sampled_1)").unwrap(), "{source}");
    }
    assert!(!source.contains("llg_sampled_copy("), "{source}");

    assert!(!source.contains("llg_sampled_value("), "{source}");
    assert!(!source.contains("llg_sampled_real("), "{source}");
    // The registrations precede the start code that calls them.
    let defined = source
        .find("static int32_t llg_model_assertions_init(void)")
        .unwrap();
    assert!(defined < source.find("llg_model_assertions_init()) goto").unwrap());
}
