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
