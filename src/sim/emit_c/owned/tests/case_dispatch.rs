//! A case whose items are known constants of its selector's width dispatches
//! through a C `switch`; any other case keeps the compares in item order.
use super::super::statements::case_labels;
use super::*;

fn item(values: &[u64], width: u32) -> IrCaseItem {
    IrCaseItem::new(
        values.iter().map(|&value| number(value, width)).collect(),
        Vec::new(),
    )
}

#[test]
fn first_item_naming_a_value_takes_its_label() {
    let items = [
        item(&[0], 7),
        item(&[1, 2], 7),
        item(&[], 7),
        item(&[2, 127], 7),
    ];
    for kind in [IrCaseKind::Exact, IrCaseKind::Casez, IrCaseKind::Casex] {
        assert_eq!(
            case_labels(kind, 7, &items),
            Some(vec![(0, 0, 1), (1, 1, 1), (2, 1, 2), (127, 3, 1)])
        );
    }
}

#[test]
fn wildcards_other_widths_and_other_kinds_keep_the_compares() {
    let mut unknown = number(4, 7);
    if let IrExprKind::Const(constant) = &mut unknown.kind {
        constant.z[0] = 1;
    }
    let wildcard = [item(&[0], 7), IrCaseItem::new(vec![unknown], Vec::new())];
    assert_eq!(case_labels(IrCaseKind::Casez, 7, &wildcard), None);
    assert_eq!(case_labels(IrCaseKind::Exact, 8, &[item(&[0], 7)]), None);
    assert_eq!(case_labels(IrCaseKind::Exact, 65, &[item(&[0], 65)]), None);
    assert_eq!(case_labels(IrCaseKind::Inside, 7, &[item(&[0], 7)]), None);
    let computed = IrCaseItem::new(vec![add(number(1, 7), number(2, 7), 7)], Vec::new());
    assert_eq!(case_labels(IrCaseKind::Exact, 7, &[computed]), None);
    assert_eq!(case_labels(IrCaseKind::Exact, 7, &[item(&[], 7)]), None);
}

#[test]
fn labels_count_the_items_naming_each_value() {
    // An item naming a value twice is one match; each later item naming it
    // is another (`unique` counts them, 12.5.3).
    let items = [
        item(&[3, 3], 7),
        item(&[5], 7),
        item(&[3, 5], 7),
        item(&[3], 7),
    ];
    assert_eq!(
        case_labels(IrCaseKind::Exact, 7, &items),
        Some(vec![(3, 0, 3), (5, 1, 2)])
    );
}

use crate::sim::value_backend::ValueBackend;

/// The body of `case_kind (selector) 0, 5: ; 9: ; endcase` on `backend`,
/// signal 0 `G_s` being 7 bits wide.
fn dispatched(kind: IrCaseKind, selector: IrExpr, backend: ValueBackend) -> String {
    let mut model = IrModel::new("case_dispatch".to_owned(), 1).unwrap();
    let ty = IrType::Packed {
        width: 7,
        signed: false,
        two_state: false,
    };
    model
        .signals
        .push(IrSignal::new("G_s".to_owned(), None, ty, None).unwrap());
    let effects = crate::sim::execution::EffectSummaries::new(&model);
    let reads = SampledReads::default();
    let ctx = RCtx {
        value_backend: backend,
        model: &model,
        effects: &effects,
        func: None,
        sampled: false,
        activation_label: None,
        constants: None,
        sampled_reads: &reads,
    };
    let mut frame = Frame::new(&ctx);
    let statement = IrStmt::Case {
        sel: selector,
        kind,
        items: vec![item(&[0, 5], 7), item(&[9], 7)],
        check: IrUniquePriorityCheck::None,
    };
    frame.statement(&statement).unwrap();
    frame.body().into_owned()
}

fn signal() -> IrExpr {
    IrExpr::new(IrExprKind::SigRead(0), 7, false, None)
}

#[test]
fn an_exact_case_compares_no_item_with_an_unknown_selector() {
    // A known item never case-equals a selector with an X or Z bit (12.5).
    let body = dispatched(IrCaseKind::Exact, signal(), ValueBackend::Compact);
    assert!(
        body.contains("if (LLG_NV_B(&_llg_t[0], 7, 0) == 0) {"),
        "{body}"
    );
    assert!(!body.contains("} else {"), "{body}");
    assert!(!body.contains("sv4_case_eq"), "{body}");
    // The legacy backend keeps the routines.
    let body = dispatched(IrCaseKind::Exact, signal(), ValueBackend::Legacy);
    assert!(body.contains("} else {"), "{body}");
    assert!(body.contains("sv4_case_eq_to("), "{body}");
}

#[test]
fn wildcard_cases_compare_both_planes_in_line() {
    for (kind, form, routine) in [
        (IrCaseKind::Casez, "LLG_NX_CASEZ(", "sv4_casez_eq"),
        (IrCaseKind::Casex, "LLG_NX_CASEX(", "sv4_casex_eq"),
    ] {
        let body = dispatched(kind, signal(), ValueBackend::Compact);
        assert!(
            body.contains(&format!(
                "{form}LLG_NV_A(&_llg_t[0], 7, 0), LLG_NV_B(&_llg_t[0], 7, 0), 9ULL, 0ULL)"
            )),
            "{body}"
        );
        assert!(!body.contains(routine), "{body}");
    }
}

#[test]
fn a_selector_of_a_routine_is_tested_with_its_shape() {
    // A power keeps the routines: its temporary has the routine's shape,
    // which the test compares, and the compares stay the routines'.
    let power = IrExpr::new(
        IrExprKind::Bin {
            op: IrBinOp::Pow,
            a: Box::new(signal()),
            b: Box::new(number(2, 7)),
        },
        7,
        false,
        None,
    );
    let body = dispatched(IrCaseKind::Exact, power, ValueBackend::Compact);
    assert!(
        body.contains("if (LLG_NV_TB(&_llg_t[0], 7, 0) == 0) {"),
        "{body}"
    );
    assert!(body.contains("} else {"), "{body}");
    assert!(body.contains("sv4_case_eq_to("), "{body}");
    assert!(!body.contains("LLG_NX_SAME("), "{body}");
}
