//! Wide trees: which wide expressions are lowered to the word kernels, and
//! that each renders its known branch on the leaves' words and its exact
//! branch with the exact routines, behind one test.
use super::*;

fn packed(width: u32, signed: bool) -> IrType {
    IrType::Packed {
        width,
        signed,
        two_state: false,
    }
}

/// Signals 0 `G_a`, 1 `G_b` (128 bits), 2 `G_c` (8 bits), 3 `G_s` (signed
/// 100 bits), 4 `G_r` (129 bits) and the function `f_wide` of no argument.
fn model() -> IrModel {
    let mut model = IrModel::new("wide".to_owned(), 1).unwrap();
    for (name, ty) in [
        ("G_a", packed(128, false)),
        ("G_b", packed(128, false)),
        ("G_c", packed(8, false)),
        ("G_s", packed(100, true)),
        ("G_r", packed(129, false)),
    ] {
        model
            .signals
            .push(IrSignal::new(name.to_owned(), None, ty, None).unwrap());
    }
    model.funcs.push(IrFunc::new(
        "f_wide".to_owned(),
        Some(packed(128, false)),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![IrStmt::Return {
            value: Some(Box::new(read(0))),
        }],
    ));
    model
}

fn read(signal: usize) -> IrExpr {
    let (width, signed) = match signal {
        0 | 1 => (128, false),
        2 => (8, false),
        3 => (100, true),
        _ => (129, false),
    };
    IrExpr::new(IrExprKind::SigRead(signal), width, signed, None)
}

fn binary(op: IrBinOp, a: IrExpr, b: IrExpr, width: u32, signed: bool) -> IrExpr {
    IrExpr::new(
        IrExprKind::Bin {
            op,
            a: Box::new(a),
            b: Box::new(b),
        },
        width,
        signed,
        None,
    )
}

fn context(model: &IrModel) -> RCtx<'_> {
    RCtx {
        value_backend: crate::sim::value_backend::ValueBackend::Compact,
        model,
        effects: Box::leak(Box::new(crate::sim::execution::EffectSummaries::new(model))),
        func: None,
        sampled: false,
        activation_label: None,
        constants: None,
        sampled_reads: Box::leak(Box::default()),
    }
}

/// The body of the store value `wide_assigned` renders for `expr` and a
/// target of the given shape, or `None` when it is no wide tree.
fn assigned(expr: &IrExpr, width: u32, signed: bool) -> Option<String> {
    let model = model();
    let ctx = context(&model);
    let mut frame = Frame::new(&ctx);
    model.validate_expr(expr, None).unwrap();
    let (view, exact) = frame.wide_assigned(expr, width, signed, false).unwrap()?;
    assert_eq!((view.width, view.signed), (width, signed));
    assert_eq!(view.address(), "&llg_class_view");
    frame.discard(view);
    frame.discard(exact);
    assert!(
        frame.slots.iter().all(|live| !live),
        "every temporary is released"
    );
    Some(frame.body().into_owned())
}

/// The body of `expr` evaluated as an expression.
fn rendered(expr: &IrExpr) -> String {
    let model = model();
    let ctx = context(&model);
    let mut frame = Frame::new(&ctx);
    model.validate_expr(expr, None).unwrap();
    let value = frame.expression(expr).unwrap();
    frame.discard(value);
    assert!(frame.slots.iter().all(|live| !live));
    frame.body().into_owned()
}

#[test]
fn a_wide_store_value_is_one_kernel_expression_and_one_exact_rendering() {
    let expr = binary(
        IrBinOp::Add,
        binary(IrBinOp::BitXor, read(0), read(1), 128, false),
        read(1),
        128,
        false,
    );
    let body = assigned(&expr, 128, false).expect("a wide tree");
    assert_eq!(
        body,
        "    if (LLG_NV_EXACT((LLG_WV_U(&G_a, 128, 0) | LLG_WV_U(&G_b, 128, 0)) != 0)) {\n    \
         sv4_xor_to(&_llg_t[0], &G_a, &G_b);\n    \
         sv4_add_to(&_llg_t[0], &_llg_t[0], &G_b);\n    \
         llg_class_view = _llg_t[0];\n    \
         } else {\n    \
         LLG_WV_BIND(&llg_class_view, &_llg_t[0], llg_cw_add((llg_class_words + 2), \
         llg_cw_xor((llg_class_words + 0), LLG_WV_A(&G_a, 128, 0), LLG_WV_A(&G_b, 128, 0), 2u), \
         LLG_WV_A(&G_b, 128, 0), 2u, 128u), 128u, 0);\n    \
         }\n    \
         sv4_destroy(&_llg_t[0]);\n"
    );
}

#[test]
fn a_store_conversion_and_narrow_parts_join_the_tree() {
    // {c, a} into 129 bits after the 136-bit concatenation is truncated.
    let concat = IrExpr::new(
        IrExprKind::Concat {
            parts: vec![read(2), read(0)],
        },
        136,
        false,
        None,
    );
    let body = assigned(&concat, 129, false).expect("a wide tree");
    assert!(
        body.contains("llg_cw_put_word((llg_class_words + 0), 128u, 8u, LLG_NV_A(&G_c, 8, 0))"),
        "{body}"
    );
    assert!(
        body.contains(
            "llg_cw_put_bits((llg_class_words + 0), 0u, LLG_WV_A(&G_a, 128, 0), 0u, 128u)"
        ),
        "{body}"
    );
    assert!(
        body.contains("llg_cw_extend((llg_class_words + 3), 3u, 129u, "),
        "{body}"
    );
    assert!(body.contains("LLG_NV_B(&G_c, 8, 0)"), "{body}");
    // A signed source extends by its sign.
    let body = assigned(
        &binary(IrBinOp::BitAnd, read(3), read(3), 100, true),
        128,
        false,
    )
    .expect("a wide tree");
    assert!(
        body.contains("llg_cw_extend((llg_class_words + 2), 2u, 128u, llg_cw_and(")
            && body.contains(", 100u, 1), 128u, 0);"),
        "{body}"
    );
}

#[test]
fn leaves_with_nothing_to_compute_and_impure_operands_are_no_wide_tree() {
    assert!(assigned(&read(0), 128, false).is_none());
    // An unknown constant would make the test constant.
    let mut unknown = IrExpr::new(
        IrExprKind::Const(IrConst {
            bits: vec![1, 0],
            x: vec![0, 1],
            z: vec![0, 0],
            width: 128,
            signed: false,
            real: None,
            fill: None,
        }),
        128,
        false,
        None,
    );
    if let IrExprKind::Const(constant) = &mut unknown.kind {
        constant.x[1] = 1;
    }
    assert!(assigned(
        &binary(IrBinOp::BitOr, read(0), unknown, 128, false),
        128,
        false
    )
    .is_none());
    let call = IrExpr::new(
        IrExprKind::CallFn(Box::new(IrCallExpr::new(
            0,
            Vec::new(),
            IrDepth::PROC,
            false,
        ))),
        128,
        false,
        None,
    );
    assert!(assigned(
        &binary(IrBinOp::BitOr, read(0), call, 128, false),
        128,
        false
    )
    .is_none());
}

#[test]
fn a_comparison_or_reduction_of_wide_operands_reads_their_words() {
    let body = rendered(&binary(IrBinOp::Eq, read(0), read(1), 1, false));
    assert!(
        body.contains(
            "((uint64_t)llg_cw_same(LLG_WV_A(&G_a, 128, 0), LLG_WV_A(&G_b, 128, 0), 2u))"
        ),
        "{body}"
    );
    assert!(body.contains("sv4_eq_to("), "{body}");
    // Signed operands of another width extend to the common shape.
    let body = rendered(&binary(IrBinOp::Lt, read(3), read(3), 1, false));
    assert!(body.contains("llg_cw_signed_order("), "{body}");
    let reduce = IrExpr::new(
        IrExprKind::Un {
            op: IrUnOp::RedAnd,
            a: Box::new(read(4)),
        },
        1,
        false,
        None,
    );
    let body = rendered(&reduce);
    assert!(
        body.contains("((uint64_t)llg_cw_all(LLG_WV_A(&G_r, 129, 0), 3u, 129u))"),
        "{body}"
    );
    assert!(body.contains("LLG_WV_U(&G_r, 129, 0)"), "{body}");
}
