//! Narrow owners: what a value of at most 64 bits costs besides its native
//! operations. No destroy on the compact backend, no copy of an element read
//! for one consumer, locals initialized with one store, and two-state locals
//! read without an unknown test.
use super::*;
use crate::sim::emit_c::constants::PackedConstants;
use crate::sim::value_backend::ValueBackend;

fn context<'m>(
    model: &'m IrModel,
    effects: &'m crate::sim::execution::EffectSummaries,
    sampled_reads: &'m SampledReads,
    backend: ValueBackend,
    constants: Option<&'m PackedConstants>,
) -> RCtx<'m> {
    RCtx {
        value_backend: backend,
        model,
        effects,
        func: None,
        sampled: false,
        activation_label: None,
        constants,
        sampled_reads,
    }
}

/// Array 0 `memory`: eight 16-bit four-state cells, `[0:7]`; signal 0
/// `G_i`, a 32-bit index.
fn model() -> IrModel {
    let mut model = IrModel::new("narrow_owners".to_owned(), 1).unwrap();
    model.arrays.push(
        IrArray::new(
            "memory".to_owned(),
            "memory".to_owned(),
            16,
            false,
            vec![(0, 7)],
        )
        .unwrap(),
    );
    let ty = IrType::Packed {
        width: 32,
        signed: false,
        two_state: false,
    };
    model
        .signals
        .push(IrSignal::new("G_i".to_owned(), None, ty, None).unwrap());
    model
}

fn element(index: IrExpr) -> IrExpr {
    IrExpr::new(
        IrExprKind::ArrayRead {
            arr: 0,
            indices: vec![index],
            elem_sel: IrElemSel::Whole,
        },
        16,
        false,
        None,
    )
}

fn index_signal() -> IrExpr {
    IrExpr::new(IrExprKind::SigRead(0), 32, false, None)
}

#[test]
fn narrow_owners_are_not_destroyed_on_the_compact_backend() {
    let model = model();
    let effects = crate::sim::execution::EffectSummaries::new(&model);
    let reads = SampledReads::default();
    for (backend, width, destroyed) in [
        (ValueBackend::Compact, 1, false),
        (ValueBackend::Compact, 64, false),
        (ValueBackend::Compact, 65, true),
        (ValueBackend::Legacy, 8, true),
    ] {
        let ctx = context(&model, &effects, &reads, backend, None);
        let mut frame = Frame::new(&ctx);
        let value = frame.reserve(width, false);
        frame.discard(value);
        assert!(frame.slots.iter().all(|used| !used));
        assert_eq!(
            frame.body().contains("sv4_destroy("),
            destroyed,
            "{width} bits: {}",
            frame.body()
        );
    }
}

#[test]
fn whole_element_reads_borrow_the_cell() {
    let model = model();
    let effects = crate::sim::execution::EffectSummaries::new(&model);
    let reads = SampledReads::default();
    let constants = PackedConstants::default();
    let ctx = context(
        &model,
        &effects,
        &reads,
        ValueBackend::Compact,
        Some(&constants),
    );

    // A constant index in range selects the cell here: no index code.
    let mut frame = Frame::new(&ctx);
    let value = frame.operand(&element(number(3, 32))).unwrap();
    assert!(value.slot.is_none() && value.borrowed_address.is_some());
    frame.discard(value);
    let body = frame.body();
    assert!(!body.contains("index_i64("), "{body}");
    assert!(!body.contains("sv4_clone("), "{body}");

    // A run-time index borrows the cell or the model constant holding the
    // element's default; the index itself is read in place.
    let mut frame = Frame::new(&ctx);
    let value = frame.operand(&element(index_signal())).unwrap();
    assert!(value.slot.is_none());
    frame.discard(value);
    assert!(frame.slots.iter().all(|used| !used));
    let body = frame.body();
    assert!(!body.contains("sv4_clone("), "{body}");
    assert!(!body.contains("sv4_copy("), "{body}");
    // A narrow index is converted from its words.
    assert!(body.contains("llg_nv_index_i64(LLG_NV_A(&G_i, "), "{body}");
    assert!(!body.contains("sv4_to_index_i64("), "{body}");
    assert!(body.contains(": &llg_constant_0;"), "{body}");
    assert_eq!(
        constants.operands(),
        vec![("llg_constant_0".to_owned(), 16, false)]
    );
    let lifecycle = constants.lifecycle();
    assert!(
        lifecycle.contains("sv4_x_to(&llg_constant_0, 16, 0);"),
        "{lifecycle}"
    );

    // Without a constant pool the default is built where it is used: the
    // read puts the cell's words, or X, into a temporary.
    let ctx = context(&model, &effects, &reads, ValueBackend::Compact, None);
    let mut frame = Frame::new(&ctx);
    let value = frame.operand(&element(index_signal())).unwrap();
    assert!(value.slot.is_some());
    frame.discard(value);
    let body = frame.body();
    assert!(!body.contains("sv4_clone("), "{body}");
    assert!(body.contains("llg_nv_put4(&_llg_t[0], LLG_NV_A("), "{body}");
    assert!(
        body.contains("else llg_nv_put_x(&_llg_t[0], 16, 0);"),
        "{body}"
    );
}

#[test]
fn an_element_target_without_effects_stores_a_borrowed_right_hand_side() {
    let model = model();
    let effects = crate::sim::execution::EffectSummaries::new(&model);
    let reads = SampledReads::default();
    let constants = PackedConstants::default();
    let ctx = context(
        &model,
        &effects,
        &reads,
        ValueBackend::Compact,
        Some(&constants),
    );
    let mut frame = Frame::new(&ctx);
    frame
        .statement(&IrStmt::Assign {
            lhs: IrLhs::ArrayElem {
                arr: 0,
                indices: vec![index_signal()],
                elem_sel: IrElemSel::Whole,
            },
            rhs: element(number(2, 32)),
            nba: false,
        })
        .unwrap();
    assert!(frame.slots.is_empty(), "{}", frame.body());
    let body = frame.body();
    assert!(!body.contains("sv4_clone("), "{body}");
    assert_eq!(body.matches("llg_nv_index_i64(").count(), 1, "{body}");
}

fn local(name: &str, width: u32, signed: bool, two_state: bool, init: Option<IrExpr>) -> IrStmt {
    IrStmt::DeclLocal {
        name: name.to_owned(),
        width,
        signed,
        init: init.map(Box::new),
        two_state,
    }
}

fn signed_number(value: u64, width: u32) -> IrExpr {
    let mut expr = number(value, width);
    expr.signed = true;
    if let IrExprKind::Const(constant) = &mut expr.kind {
        constant.signed = true;
    }
    expr
}

#[test]
fn a_local_with_a_known_initializer_is_one_store() {
    let model = model();
    let effects = crate::sim::execution::EffectSummaries::new(&model);
    let reads = SampledReads::default();
    let ctx = context(&model, &effects, &reads, ValueBackend::Compact, None);
    let mut frame = Frame::new(&ctx);
    for statement in [
        local("n", 32, false, true, Some(number(5, 32))),
        // Extended by the literal's own sign, as a store casts it.
        local("m", 16, false, false, Some(signed_number(0xf0, 8))),
        local("x", 5, true, false, None),
        local("z", 7, false, true, None),
    ] {
        frame.statement(&statement).unwrap();
    }
    let body = frame.body();
    for store in [
        "5ULL, 32, 0);",
        "65520ULL, 16, 0);",
        "llg_nv_put_x(",
        "0ULL, 7, 0);",
    ] {
        assert!(body.contains(store), "{store}: {body}");
    }
    for absent in ["sv4_move(", "sv4_to_two_state", "sv4_destroy(", "sv4_x_to("] {
        assert!(!body.contains(absent), "{absent}: {body}");
    }
    assert_eq!(body.matches("llg_nv_put").count(), 4, "{body}");
}

fn local_read(name: &str) -> IrExpr {
    IrExpr::new(IrExprKind::LocalRead(name.to_owned()), 32, false, None)
}

/// `name = name + 1` after its declaration, in a frame whose cells are
/// proven; the rendered body.
fn incremented_local(two_state: bool, backend: ValueBackend, vpi_catalog: bool) -> String {
    let mut model = model();
    model.vpi_catalog = vpi_catalog;
    let effects = crate::sim::execution::EffectSummaries::new(&model);
    let reads = SampledReads::default();
    let ctx = context(&model, &effects, &reads, backend, None);
    let statements = vec![
        local("k", 32, false, two_state, Some(number(0, 32))),
        IrStmt::Assign {
            lhs: IrLhs::WholeRef {
                addr: "&k".to_owned(),
                width: 32,
                signed: false,
                two_state,
                shortreal: false,
            },
            rhs: add(local_read("k"), number(1, 32), 32),
            nba: false,
        },
    ];
    let mut frame = Frame::new(&ctx);
    frame.cell_eligibility = super::super::frame_cells::CellEligibility::analyze(&ctx, &statements);
    for statement in &statements {
        frame.statement(statement).unwrap();
    }
    frame.body().into_owned()
}

#[test]
fn two_state_locals_in_proven_cells_skip_the_unknown_test() {
    let body = incremented_local(true, ValueBackend::Compact, false);
    assert!(body.contains("LLG_NV_ADD(LLG_NV_A("), "{body}");
    assert!(!body.contains("LLG_NV_EXACT"), "{body}");
    assert!(!body.contains("LLG_NV_B("), "{body}");
    // A four-state local can hold X; a catalog model's applications can
    // write any automatic: both keep the test.
    for body in [
        incremented_local(false, ValueBackend::Compact, false),
        incremented_local(true, ValueBackend::Compact, true),
    ] {
        assert!(
            body.contains("LLG_NV_EXACT((LLG_NV_B(_llg_local_"),
            "{body}"
        );
    }
}

#[test]
fn a_store_into_a_two_state_cell_must_convert() {
    let model = model();
    let effects = crate::sim::execution::EffectSummaries::new(&model);
    let reads = SampledReads::default();
    let ctx = context(&model, &effects, &reads, ValueBackend::Compact, None);
    let mut frame = Frame::new(&ctx);
    frame.two_state_cells.insert("_llg_cell".to_owned());
    let value = frame.reserve(32, false);
    let error = frame
        .check_two_state_store("_llg_cell", &value)
        .unwrap_err();
    assert!(error.contains("not converted to two states"), "{error}");
    let value = frame.convert(value, 32, false, true, false);
    frame.check_two_state_store("_llg_cell", &value).unwrap();
    frame.discard(value);
}
