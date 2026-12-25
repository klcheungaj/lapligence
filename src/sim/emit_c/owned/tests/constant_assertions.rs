//! An assert or assume of a constant property that holds, with no pass
//! action, is neither registered nor rendered (`IrModel::evaluated_assertions`),
//! and its fail action's descriptor, which nothing references, may go unused;
//! every other constant property keeps its registration and actions.
use super::*;
use crate::sim::emit_c::model::render_with_sharing_threshold;
use crate::sim::ir::IrAssertionCoverage;

fn constant(bits: u64, x: u64, width: u32) -> IrExpr {
    IrExpr::new(
        IrExprKind::Const(
            IrConst::packed(vec![bits], vec![x], vec![], width, false, None).unwrap(),
        ),
        width,
        false,
        None,
    )
}

fn assertion(identity: u64, kind: IrConcurrentAssertionKind, consequent: IrExpr) -> IrAssertion {
    let fail_action = matches!(identity, 1 | 4).then(|| format!("p_fail_{identity}"));
    IrAssertion::new(
        identity,
        "tb".to_owned(),
        format!("a{identity}"),
        "tb:1".to_owned(),
        kind,
        0,
        true,
        None,
        None,
        consequent,
        true,
        None,
        fail_action,
    )
}

fn model(coverage: bool) -> ExecutionModel {
    let mut model = IrModel::new("constant_assertions".to_owned(), 1).unwrap();
    model.signals.push(
        IrSignal::new(
            "G_clk".to_owned(),
            None,
            IrType::Packed {
                width: 1,
                signed: false,
                two_state: false,
            },
            None,
        )
        .unwrap(),
    );
    let assert = IrConcurrentAssertionKind::Assert;
    // Holds: one, a known 1 beside an X bit, and an assume of one.
    model
        .assertions
        .push(assertion(1, assert, constant(1, 0, 1)));
    model
        .assertions
        .push(assertion(2, assert, constant(0b10, 0b01, 2)));
    model.assertions.push(assertion(
        3,
        IrConcurrentAssertionKind::Assume,
        constant(1, 0, 1),
    ));
    // Fail or count: zero, X, a cover of one.
    model
        .assertions
        .push(assertion(4, assert, constant(0, 0, 1)));
    model
        .assertions
        .push(assertion(5, assert, constant(0, 1, 1)));
    model.assertions.push(assertion(
        6,
        IrConcurrentAssertionKind::Cover,
        constant(1, 0, 1),
    ));
    // The fail actions of a dropped (1) and of a kept assertion (4).
    for identity in [1, 4] {
        model.processes.push(IrProcess::new(
            format!("p_fail_{identity}"),
            format!("tb.assertion[{identity}].fail"),
            IrShape::RunOnce,
            Vec::new(),
            Vec::new(),
        ));
    }
    if coverage {
        model.assertion_coverage = Some(IrAssertionCoverage::default());
    }
    ExecutionModel::lower(model).unwrap()
}

/// Registered identities, plain or batched (`AssertionBatches`).
fn registered(source: &str) -> Vec<u64> {
    registration_rows(source, "llg_reg_assertion")
        .into_iter()
        .map(|row| {
            row_field(&row, "identity")
                .unwrap()
                .trim_end_matches("ULL")
                .parse()
                .unwrap()
        })
        .collect()
}

#[test]
fn constant_properties_that_hold_unseen_are_not_registered() {
    let source = render_with_sharing_threshold(&model(false), 4).unwrap();
    assert_eq!(registered(&source), vec![4, 5, 6], "{source}");
    for index in 0..3 {
        assert!(
            !source.contains(&format!("llg_assertion_{index}_consequent")),
            "{source}"
        );
    }
    // A batch evaluates the failing asserts; the cover keeps its predicate.
    let forms = registration_rows(&source, "llg_reg_assertion")
        .into_iter()
        .map(|row| row_field(&row, "form").unwrap().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        forms,
        [
            "LLG_ASSERTION_FORM_BATCHED",
            "LLG_ASSERTION_FORM_BATCHED",
            "LLG_ASSERTION_FORM_PREDICATE"
        ],
        "{source}"
    );
    assert!(
        registration_rows(&source, "llg_reg_assertion_batch")[0].contains(".members = 2u"),
        "{source}"
    );
    assert!(source.contains("llg_assertion_5_consequent"), "{source}");
    assert!(source.contains("&p_fail_4_desc"), "{source}");
    assert!(!source.contains("&p_fail_1_desc"), "{source}");
    assert!(
        source.contains("p_fail_1_desc LLG_MAYBE_UNUSED")
            && !source.contains("p_fail_4_desc LLG_MAYBE_UNUSED"),
        "{source}"
    );
}

#[test]
fn coverage_tables_keep_every_constant_property_registered() {
    let source = render_with_sharing_threshold(&model(true), 4).unwrap();
    assert_eq!(registered(&source), vec![1, 2, 3, 4, 5, 6], "{source}");
    assert!(source.contains("&p_fail_1_desc"), "{source}");
}
