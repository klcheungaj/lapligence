//! Narrow trees: which expressions are lowered, and that each is rendered
//! once natively and once exactly behind one test.
use super::*;

fn packed(width: u32, signed: bool) -> IrType {
    IrType::Packed {
        width,
        signed,
        two_state: false,
    }
}

/// Signals 0 `G_a`, 1 `G_b` (8 bits), 2 `G_s`, 3 `G_t` (signed 8 bits),
/// 4 `G_w` (100 bits) and the function `f_next` of one 8-bit argument.
fn model() -> IrModel {
    let mut model = IrModel::new("narrow".to_owned(), 1).unwrap();
    for (name, ty) in [
        ("G_a", packed(8, false)),
        ("G_b", packed(8, false)),
        ("G_s", packed(8, true)),
        ("G_t", packed(8, true)),
        ("G_w", packed(100, false)),
    ] {
        model
            .signals
            .push(IrSignal::new(name.to_owned(), None, ty, None).unwrap());
    }
    let formal = IrExpr::new(IrExprKind::FormalRead(0), 8, false, None);
    model.funcs.push(IrFunc::new(
        "f_next".to_owned(),
        Some(packed(8, false)),
        vec![IrFormal::new(false, 8, false).unwrap()],
        Vec::new(),
        Vec::new(),
        vec![IrStmt::Return {
            value: Some(Box::new(add(formal, number(1, 8), 8))),
        }],
    ));
    model
}

fn read(signal: usize) -> IrExpr {
    let (width, signed) = match signal {
        0 | 1 => (8, false),
        2 | 3 => (8, true),
        _ => (100, false),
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

use crate::sim::value_backend::ValueBackend;

fn rendered(expr: &IrExpr) -> String {
    rendered_on(expr, ValueBackend::Compact)
}

/// The rendering on `backend`: the legacy one keeps the exact routines in a
/// tree's exact branch, the compact one computes it in line when it can
/// (`narrow/xforms.rs`).
fn rendered_on(expr: &IrExpr, backend: ValueBackend) -> String {
    let model = model();
    let ctx = RCtx {
        value_backend: backend,
        model: &model,
        effects: &crate::sim::execution::EffectSummaries::new(&model),
        func: None,
        sampled: false,
        activation_label: None,
        constants: None,
        sampled_reads: &SampledReads::default(),
    };
    let mut frame = Frame::new(&ctx);
    model.validate_expr(expr, None).unwrap();
    let value = frame.expression(expr).unwrap();
    frame.discard(value);
    assert!(
        frame.slots.iter().all(|live| !live),
        "every temporary is released"
    );
    frame.body().into_owned()
}

#[test]
fn a_tree_is_one_native_expression_and_one_exact_rendering() {
    let expr = add(
        binary(IrBinOp::BitAnd, read(0), read(1), 8, false),
        number(3, 8),
        8,
    );
    let body = rendered_on(&expr, ValueBackend::Legacy);
    assert_eq!(
        body,
        "    if (LLG_NV_EXACT((LLG_NV_B(&G_a, 8, 0) | LLG_NV_B(&G_b, 8, 0)) != 0)) {\n    \
         sv4_and_to(&_llg_t[0], &G_a, &G_b);\n    \
         llg_nv_put(&_llg_t[1], 3ULL, 8, 0);\n    \
         sv4_add_to(&_llg_t[0], &_llg_t[0], &_llg_t[1]);\n    \
         sv4_destroy(&_llg_t[1]);\n    \
         } else {\n    \
         llg_nv_put(&_llg_t[0], LLG_NV_ADD(LLG_NV_AND(LLG_NV_A(&G_a, 8, 0), LLG_NV_A(&G_b, 8, 0)), 3ULL, 8), 8, 0);\n    \
         }\n    \
         sv4_destroy(&_llg_t[0]);\n"
    );
    // On the compact backend the exact branch computes both planes in line:
    // each node fills two scratch words, its second from its first; the
    // sum's operand holds no Z (an operator's result), its constant is known.
    assert_eq!(
        rendered(&expr),
        "    if (LLG_NV_EXACT((LLG_NV_B(&G_a, 8, 0) | LLG_NV_B(&G_b, 8, 0)) != 0)) {\n    \
         llg_class_words[0] = (LLG_NX_M(LLG_NV_A(&G_a, 8, 0), LLG_NV_B(&G_a, 8, 0)) & LLG_NX_M(LLG_NV_A(&G_b, 8, 0), LLG_NV_B(&G_b, 8, 0)));\n    \
         llg_class_words[1] = LLG_NX_AND_B(llg_class_words[0], LLG_NV_B(&G_a, 8, 0), LLG_NV_B(&G_b, 8, 0));\n    \
         llg_class_words[3] = LLG_NX_ARITH_B(LLG_NX_U(llg_class_words[1], 0ULL), 8);\n    \
         llg_class_words[2] = (LLG_NV_ADD(llg_class_words[0], 3ULL, 8) | llg_class_words[3]);\n    \
         llg_nv_put4(&_llg_t[0], llg_class_words[2], llg_class_words[3], 8, 0);\n    \
         } else {\n    \
         llg_nv_put(&_llg_t[0], LLG_NV_ADD(LLG_NV_AND(LLG_NV_A(&G_a, 8, 0), LLG_NV_A(&G_b, 8, 0)), 3ULL, 8), 8, 0);\n    \
         }\n"
    );
}

#[test]
fn unknown_constants_and_wide_operands_stay_exact() {
    let mut unknown = number(0xf0, 8);
    if let IrExprKind::Const(constant) = &mut unknown.kind {
        constant.x[0] = 0x0f;
    }
    let body = rendered(&binary(IrBinOp::BitAnd, read(0), unknown, 8, false));
    assert!(!body.contains("LLG_NV_"), "{body}");
    assert_eq!(body.matches("sv4_and_to(").count(), 1);
    let body = rendered(&add(read(4), number(1, 100), 100));
    assert!(!body.contains("LLG_NV_"), "{body}");
}

#[test]
fn an_operand_that_calls_is_no_part_of_a_tree() {
    let call = IrExpr::new(
        IrExprKind::CallFn(Box::new(IrCallExpr::new(
            0,
            vec![IrCallArg::Val(read(0))],
            IrDepth::PROC,
            false,
        ))),
        8,
        false,
        None,
    );
    let pure = binary(IrBinOp::BitXor, read(0), read(1), 8, false);
    let body = rendered(&add(pure, call, 8));
    // The pure operand is a tree of its own, evaluated before the call as
    // the exact path orders them; the addition of the call's result is exact.
    let tree = body
        .find("LLG_NV_XOR(")
        .expect("the pure operand is native");
    let call = body.find("f_next(").expect("the call");
    assert!(tree < call, "{body}");
    assert_eq!(body.matches("LLG_NV_EXACT(").count(), 1);
    assert!(!body.contains("LLG_NV_ADD("), "{body}");
    let add = body.rfind("sv4_add_to(").expect("the exact addition");
    assert!(add > call);
}

#[test]
fn selects_of_a_wide_vector_read_it_in_place() {
    let part = IrExpr::new(
        IrExprKind::PartSel {
            base: Box::new(read(4)),
            left: 70,
            right: 63,
        },
        8,
        false,
        None,
    );
    let body = rendered(&part);
    assert!(
        body.contains("if (LLG_NV_EXACT(LLG_NV_SLICE_B(&G_w, 100, 63, 8) != 0)) {"),
        "{body}"
    );
    assert!(body.contains("llg_nv_put(&_llg_t[0], LLG_NV_SLICE_A(&G_w, 100, 63, 8), 8, 0);"));
    // A run-time index: the whole vector is tested, and the index's range,
    // each test that calls or reads the index a disjunct of its own.
    let bit = IrExpr::new(
        IrExprKind::BitSel {
            base: Box::new(read(4)),
            idx: Box::new(read(0)),
        },
        1,
        false,
        None,
    );
    let body = rendered(&bit);
    assert!(
        body.contains(
            "if (LLG_NV_EXACT((LLG_NV_B(&G_a, 8, 0)) != 0) || LLG_NV_EXACT(llg_nv_any_b(&G_w, 100) != 0) || LLG_NV_EXACT(!(LLG_NV_BELOW(LLG_NV_A(&G_a, 8, 0), 100)))) {"
        ),
        "{body}"
    );
    assert!(body.contains("LLG_NV_SLICE_A(&G_w, 100, LLG_NV_A(&G_a, 8, 0), 1)"));
    // A part that reaches past the vector has X bits: exact.
    let past = IrExpr::new(
        IrExprKind::PartSel {
            base: Box::new(read(4)),
            left: 103,
            right: 96,
        },
        8,
        false,
        None,
    );
    assert!(!rendered(&past).contains("LLG_NV_"));
}

#[test]
fn signed_operands_compare_and_extend_by_the_common_sign() {
    let body = rendered(&binary(IrBinOp::Lt, read(2), read(3), 1, false));
    assert!(body.contains("LLG_NV_SLT(LLG_NV_A(&G_s, 8, 1), LLG_NV_A(&G_t, 8, 1), 8)"));
    // One unsigned operand makes the comparison unsigned.
    let body = rendered(&binary(IrBinOp::Lt, read(2), read(0), 1, false));
    assert!(body.contains("LLG_NV_LT(LLG_NV_A(&G_s, 8, 1), LLG_NV_A(&G_a, 8, 0))"));
    // A narrower signed operand of a signed operator is sign-extended.
    let narrow = IrExpr::new(
        IrExprKind::PartSel {
            base: Box::new(read(0)),
            left: 3,
            right: 0,
        },
        4,
        false,
        None,
    );
    let signed = IrExpr::new(
        IrExprKind::Convert {
            a: Box::new(narrow),
        },
        4,
        true,
        None,
    );
    let body = rendered(&binary(IrBinOp::Add, read(2), signed, 8, true));
    assert!(
        body.contains(
            "LLG_NV_ADD(LLG_NV_A(&G_s, 8, 1), LLG_NV_SXT(LLG_NV_PART(LLG_NV_A(&G_a, 8, 0), 0, 4), 4, 8), 8)"
        ),
        "{body}"
    );
}

#[test]
fn a_deep_chain_is_cut_into_trees_of_bounded_nesting() {
    let chain = (0..200).fold(read(0), |sum, index| {
        binary(
            IrBinOp::BitXor,
            sum,
            add(read(1), number(index, 8), 8),
            8,
            false,
        )
    });
    // A pipeline thread holds a tree this deep; a test thread does not.
    let body = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || rendered(&chain))
        .unwrap()
        .join()
        .unwrap();
    let trees = body.matches("llg_nv_put(").count();
    assert!(
        trees > 200 / super::super::narrow::NARROW_TREE_MAX_NODES,
        "{trees}"
    );
    for line in body.lines().filter(|line| line.contains("llg_nv_put(")) {
        let (mut depth, mut deepest) = (0usize, 0usize);
        for byte in line.bytes() {
            match byte {
                b'(' => {
                    depth += 1;
                    deepest = deepest.max(depth);
                }
                b')' => depth -= 1,
                _ => {}
            }
        }
        // Macro calls nest far less than the parentheses they expand to.
        assert!(deepest <= 20, "{deepest}: {line}");
        assert!(line.matches("LLG_NV_").count() <= 3 * super::super::narrow::NARROW_TREE_MAX_NODES);
    }
    // Every operand is still rendered exactly once in each branch: in line
    // in a tree of leaves, by the routines in one reading the temporary of
    // the tree before it.
    assert_eq!(body.matches("LLG_NV_XOR(").count(), 200);
    let inline = body.matches("LLG_NX_XOR_A(").count();
    assert!(inline > 0, "{body}");
    assert_eq!(body.matches("sv4_xor_to(").count() + inline, 200);
}

#[test]
fn a_condition_tests_the_value_word_without_building_a_value() {
    for backend in [ValueBackend::Legacy, ValueBackend::Compact] {
        condition_on(backend);
    }
}

fn condition_on(backend: ValueBackend) {
    let model = model();
    let ctx = RCtx {
        value_backend: backend,
        model: &model,
        effects: &crate::sim::execution::EffectSummaries::new(&model),
        func: None,
        sampled: false,
        activation_label: None,
        constants: None,
        sampled_reads: &SampledReads::default(),
    };
    let mut frame = Frame::new(&ctx);
    let condition = frame
        .condition(&binary(IrBinOp::Lt, read(0), read(1), 1, false))
        .unwrap();
    let body = frame.body().into_owned();
    assert!(frame.slots.iter().all(|live| !live));
    assert!(!body.contains("llg_nv_put("), "{body}");
    assert!(
        body.contains(&format!(
            "{condition} = (LLG_NV_LT(LLG_NV_A(&G_a, 8, 0), LLG_NV_A(&G_b, 8, 0))) != 0;"
        )),
        "{body}"
    );
    if backend == ValueBackend::Legacy {
        // The exact branch builds the value and takes its truth.
        assert_eq!(body.matches("sv4_lt_to(").count(), 1);
        assert!(body.contains(&format!("{condition} = sv4_to_bool_at(&_llg_t[0]);")));
    } else {
        // It computes the comparison in line, a result without Z.
        assert!(!body.contains("sv4_lt_to("), "{body}");
        assert!(
            body.contains(&format!(
                "{condition} = LLG_NX_TRUE(LLG_NX_KNZ(llg_class_words[0], llg_class_words[1]));"
            )),
            "{body}"
        );
    }
    // A plain read needs no tree: its truth is its known-one bits, read in
    // place.
    let mut frame = Frame::new(&ctx);
    let condition = frame.condition(&read(0)).unwrap();
    let body = frame.body();
    assert!(
        body.contains(&format!(
            "{condition} = ((LLG_NV_A(&G_a, 8, 0) & ~LLG_NV_B(&G_a, 8, 0)) != 0);"
        )),
        "{body}"
    );
    assert!(!body.contains("LLG_NV_EXACT"), "{body}");
    assert!(!body.contains("sv4_to_bool_at("), "{body}");
}

#[test]
fn a_whole_target_conversion_joins_the_tree() {
    for backend in [ValueBackend::Legacy, ValueBackend::Compact] {
        conversion_on(backend);
    }
}

fn conversion_on(backend: ValueBackend) {
    let model = model();
    let ctx = RCtx {
        value_backend: backend,
        model: &model,
        effects: &crate::sim::execution::EffectSummaries::new(&model),
        func: None,
        sampled: false,
        activation_label: None,
        constants: None,
        sampled_reads: &SampledReads::default(),
    };
    // An unsigned 8-bit sum stored in a signed two-state 16-bit target: the
    // exact branch casts and converts, the native one only widens (a known
    // unsigned value needs neither sign bits nor a two-state conversion).
    let mut frame = Frame::new(&ctx);
    let value = frame
        .narrow_assigned(&add(read(0), read(1), 8), 16, true, true)
        .unwrap()
        .expect("a narrow tree");
    assert_eq!(
        (value.width, value.signed, value.two_state),
        (16, true, true)
    );
    let lines = frame.body().lines().count();
    let value = frame.convert(value, 16, true, true, false);
    assert_eq!(
        frame.body().lines().count(),
        lines,
        "nothing left to convert"
    );
    frame.discard(value);
    let body = frame.body().into_owned();
    assert!(frame.slots.iter().all(|live| !live));
    if backend == ValueBackend::Compact {
        // In line: the zero extension keeps the sum's words, which hold no
        // Z, and the two-state conversion keeps their known ones.
        assert!(!body.contains("sv4_"), "{body}");
        assert!(
            body.contains(
                "llg_nv_put4(&_llg_t[0], LLG_NX_KNZ(llg_class_words[0], llg_class_words[1]), 0ULL, 16, 1);"
            ),
            "{body}"
        );
        return;
    }
    let exact = body.find("sv4_add_to(").unwrap();
    let cast = body
        .find("sv4_cast_to(&_llg_t[0], &_llg_t[0], 16, 1);")
        .unwrap();
    let two_state = body
        .find("sv4_to_two_state_to(&_llg_t[0], &_llg_t[0]);")
        .unwrap();
    let native = body
        .find("llg_nv_put(&_llg_t[0], LLG_NV_ADD(LLG_NV_A(&G_a, 8, 0), LLG_NV_A(&G_b, 8, 0), 8), 16, 1);")
        .unwrap_or_else(|| panic!("{body}"));
    assert!(
        exact < cast && cast < two_state && two_state < native,
        "{body}"
    );
    // A signed source extends by its sign, as the cast does.
    let mut frame = Frame::new(&ctx);
    let value = frame
        .narrow_assigned(&read(2), 16, true, false)
        .unwrap()
        .expect("a conversion of a leaf");
    frame.discard(value);
    assert!(
        frame
            .body()
            .contains("llg_nv_put(&_llg_t[0], LLG_NV_SXT(LLG_NV_A(&G_s, 8, 1), 8, 16), 16, 1);"),
        "{}",
        frame.body()
    );
    // Nothing to join: the target's own shape and four states, a constant,
    // a wide value.
    let mut frame = Frame::new(&ctx);
    assert!(frame
        .narrow_assigned(&read(0), 8, false, false)
        .unwrap()
        .is_none());
    assert!(frame
        .narrow_assigned(&number(5, 8), 16, false, true)
        .unwrap()
        .is_none());
    assert!(frame
        .narrow_assigned(&read(4), 100, false, true)
        .unwrap()
        .is_none());
    assert!(frame.body().is_empty());
}

#[test]
fn a_select_typed_signed_gives_its_descriptor_that_sign() {
    // The lowering types the slice an assignment pattern target receives
    // with the target's sign; the select routines return unsigned values.
    let slice = |signed| {
        IrExpr::new(
            IrExprKind::PartSel {
                base: Box::new(read(0)),
                left: 6,
                right: 0,
            },
            7,
            signed,
            None,
        )
    };
    let body = rendered(&slice(true));
    assert!(
        body.contains("llg_nv_put4(&_llg_t[0], llg_class_words[0], llg_class_words[1], 7, 1);"),
        "{body}"
    );
    let body = rendered_on(&slice(true), ValueBackend::Legacy);
    let exact = body
        .find("sv4_part_select_to(&_llg_t[0], &G_a, 6, 0);")
        .unwrap();
    let sign = body.find("llg_sv4_set_signed(&_llg_t[0], 1);").unwrap();
    assert!(exact < sign, "{body}");
    assert!(body.contains("llg_nv_put(&_llg_t[0], LLG_NV_PART(LLG_NV_A(&G_a, 8, 0), 0, 7), 7, 1);"));
    let body = rendered_on(&slice(false), ValueBackend::Legacy);
    assert!(!body.contains("llg_sv4_set_signed"), "{body}");
    assert!(body.contains("llg_nv_put(&_llg_t[0], LLG_NV_PART(LLG_NV_A(&G_a, 8, 0), 0, 7), 7, 0);"));
}

fn conditional(sel: IrExpr, a: IrExpr, b: IrExpr) -> IrExpr {
    let (width, signed) = (a.width, a.signed);
    IrExpr::new(
        IrExprKind::Mux {
            sel: Box::new(sel),
            a: Box::new(a),
            b: Box::new(b),
        },
        width,
        signed,
        None,
    )
}

fn bit(base: IrExpr, idx: IrExpr) -> IrExpr {
    IrExpr::new(
        IrExprKind::BitSel {
            base: Box::new(base),
            idx: Box::new(idx),
        },
        1,
        false,
        None,
    )
}

/// The exact path of a bit select names no call in an argument: a known
/// constant index is its position, another index an operand (Clang -O0
/// keeps the arguments before a nested call in stack slots per site).
#[test]
fn exact_bit_selects_pass_their_index_without_a_nested_call() {
    let body = rendered_on(&bit(read(0), number(5, 8)), ValueBackend::Legacy);
    assert!(
        body.contains("sv4_bit_select_to(&_llg_t[0], &G_a, 5ULL);"),
        "{body}"
    );
    let index = binary(IrBinOp::BitAnd, read(1), number(7, 8), 8, false);
    let body = rendered_on(&bit(read(0), index.clone()), ValueBackend::Legacy);
    assert!(body.contains("sv4_bit_select_value_to(&_llg_t["), "{body}");
    assert!(!body.contains("sv4_to_index("), "{body}");
    // In line on the compact backend at an index that is a leaf: no call.
    let body = rendered(&bit(read(0), read(1)));
    assert!(!body.contains("sv4_"), "{body}");
    assert!(body.contains("LLG_NX_BIT("), "{body}");
}

/// The native conditional names its selector twice: a selector that holds
/// a conditional is a tree of its own, read once from its temporary.
#[test]
fn a_selector_holding_a_conditional_is_its_own_tree() {
    let inner = conditional(read(0), read(1), number(1, 8));
    let body = rendered(&conditional(inner, read(0), read(1)));
    assert_eq!(body.matches("LLG_NV_MUX(").count(), 2, "{body}");
    assert!(
        body.contains("LLG_NV_MUX(LLG_NV_A(&_llg_t[0], 8, 0), "),
        "{body}"
    );
    // Both renderings of the inner tree put its planned shape (its exact
    // branch is a form): the outer one reads its temporary as a leaf, by its
    // unknown plane and in line. On the legacy backend the inner exact
    // branch calls the routines, whose result's shape the test compares.
    assert!(
        body.contains("LLG_NV_B(&_llg_t[0], 8, 0)") && !body.contains("LLG_NV_TB("),
        "{body}"
    );
    assert!(
        body.contains("LLG_NX_MUX_A(") && !body.contains("sv4_mux_to("),
        "{body}"
    );
    let legacy = rendered_on(
        &conditional(
            conditional(read(0), read(1), number(1, 8)),
            read(0),
            read(1),
        ),
        ValueBackend::Legacy,
    );
    assert!(legacy.contains("LLG_NV_TB(&_llg_t[0], 8, 0)"), "{legacy}");
    let body = rendered(&conditional(
        binary(IrBinOp::Lt, read(0), read(1), 1, false),
        read(0),
        read(1),
    ));
    assert!(
        body.contains("LLG_NV_MUX(LLG_NV_LT(LLG_NV_A(&G_a, 8, 0), LLG_NV_A(&G_b, 8, 0)), "),
        "{body}"
    );
}

fn call(argument: IrExpr) -> IrExpr {
    IrExpr::new(
        IrExprKind::CallFn(Box::new(IrCallExpr::new(
            0,
            vec![IrCallArg::Val(argument)],
            IrDepth::PROC,
            false,
        ))),
        8,
        false,
        None,
    )
}

/// A call that both renderings evaluate before anything else is a leaf of
/// its tree: it runs first, and its result, which keeps the return type's
/// shape, is read in place by its unknown plane.
#[test]
fn a_call_evaluated_first_is_a_leaf() {
    let body = rendered(&add(call(read(0)), read(1), 8));
    let call_at = body.find("f_next(").expect("the call");
    let test = body.find("LLG_NV_EXACT(").expect("the tree's test");
    assert!(call_at < test, "{body}");
    assert!(
        body.contains("LLG_NV_ADD(LLG_NV_A(&_llg_t[1], 8, 0), LLG_NV_A(&G_b, 8, 0), 8)"),
        "{body}"
    );
    assert!(body.contains("LLG_NV_B(&_llg_t[1], 8, 0)"), "{body}");
    assert!(
        !body.contains("LLG_NV_TB(") && !body.contains("sv4_add_to("),
        "{body}"
    );
    // A call as a second operand or as a conditional's selector runs where
    // the exact path orders it: no tree is built around it.
    let body = rendered(&add(read(1), call(read(0)), 8));
    assert!(!body.contains("LLG_NV_ADD("), "{body}");
    let body = rendered(&conditional(
        binary(IrBinOp::Eq, call(read(0)), read(1), 1, false),
        read(0),
        read(1),
    ));
    assert!(!body.contains("LLG_NV_MUX("), "{body}");
}

/// The body and the C condition of `expr` tested as a condition.
fn condition_body(expr: &IrExpr, backend: ValueBackend) -> (String, String) {
    let model = model();
    let ctx = RCtx {
        value_backend: backend,
        model: &model,
        effects: &crate::sim::execution::EffectSummaries::new(&model),
        func: None,
        sampled: false,
        activation_label: None,
        constants: None,
        sampled_reads: &SampledReads::default(),
    };
    let mut frame = Frame::new(&ctx);
    model.validate_expr(expr, None).unwrap();
    let condition = frame.condition(expr).unwrap();
    assert!(frame.slots.iter().all(|live| !live));
    (frame.body().into_owned(), condition)
}

/// `&&` whose right operand calls: the left operand is tested by its words
/// and decides the result alone, the right one runs only in the other
/// branch; on the compact backend both operands' planes are combined in
/// line, so the result keeps its shape and the condition tests it in place.
#[test]
fn a_short_circuit_with_a_call_combines_its_operands_in_line() {
    let right = binary(IrBinOp::Gt, call(read(0)), read(1), 1, false);
    let expr = binary(IrBinOp::LogAnd, read(0), right, 1, false);
    for backend in [ValueBackend::Compact, ValueBackend::Legacy] {
        let (body, condition) = condition_body(&expr, backend);
        // The left operand is copied: the call may write it.
        assert!(
            body.contains(
                "if ((!((LLG_NV_A(&_llg_t[0], 8, 0) & ~LLG_NV_B(&_llg_t[0], 8, 0)) != 0) && "
            ),
            "{body}"
        );
        let decided = body.find(", 0ULL, 1, 0);").expect("the decided result");
        let call_at = body.find("f_next(").expect("the call");
        assert!(
            decided < body.find("} else {").unwrap() && call_at > decided,
            "{body}"
        );
        if backend == ValueBackend::Compact {
            assert!(
                body.contains("LLG_NX_LAND_A(") && !body.contains("sv4_logand_to("),
                "{body}"
            );
            assert!(
                body.contains(&format!("{condition} = ((LLG_NV_A(&_llg_t[")),
                "{body}"
            );
            assert!(!body.contains("sv4_to_bool_at("), "{body}");
        } else {
            assert!(body.contains("sv4_logand_to("), "{body}");
            assert!(body.contains("sv4_to_bool_at("), "{body}");
        }
    }
}
