use crate::sim::execution::{ExecutionModel, ExecutionTerminator, TriggerPlan};
use crate::sim::ir::{
    IrDependency, IrExpr, IrExprKind, IrLhs, IrModel, IrModelParts, IrProcess, IrProcessKind,
    IrShape, IrSignal, IrStmt, IrType,
};
use crate::sim::semantic::Origin;

const A: usize = 0;
const B: usize = 1;
const X: usize = 2;
const Y: usize = 3;
const NAMES: [&str; 4] = ["a", "b", "x", "y"];

/// `target = source`.
fn assign(target: usize, source: usize) -> IrStmt {
    IrStmt::Assign {
        lhs: IrLhs::Whole(target),
        rhs: IrExpr::new(IrExprKind::SigRead(source), 1, false, None),
        nba: false,
    }
}

fn sensitive_to(reads: &[usize]) -> Vec<IrDependency> {
    reads
        .iter()
        .map(|&signal| IrDependency::scalar(NAMES[signal]))
        .collect()
}

/// A continuous assignment of `body`, sensitive to `reads`: lowering names the
/// operands of a branch the optimizer later removes.
fn driver(name: &str, reads: &[usize], body: Vec<IrStmt>) -> IrProcess {
    IrProcess::new(
        name.to_owned(),
        format!("top.{name}"),
        IrShape::SensLoop {
            reads: sensitive_to(reads),
        },
        Vec::new(),
        body,
    )
    .into_continuous_assignment()
}

/// `always_comb body`, sensitive to `reads`.
fn always_comb(name: &str, reads: &[usize], body: Vec<IrStmt>) -> IrProcess {
    IrProcess::new_with_kind(
        name.to_owned(),
        format!("top.{name}"),
        IrProcessKind::Comb,
        IrShape::SensLoop {
            reads: sensitive_to(reads),
        },
        Vec::new(),
        body,
        Origin::Synthetic {
            reason: "member dependency test".to_owned(),
        },
    )
}

/// The dependencies of `processes`, in their order, after pruning, from the
/// execution trigger; the lowered shapes must name the same.
fn dependencies(processes: Vec<IrProcess>) -> Vec<Vec<IrDependency>> {
    let signals = NAMES
        .iter()
        .map(|name| {
            IrSignal::new(
                (*name).to_owned(),
                None,
                IrType::packed(1, false).unwrap(),
                None,
            )
            .unwrap()
        })
        .collect();
    let spawns = processes
        .iter()
        .map(|process| process.c_name().to_owned())
        .collect();
    let mut ir = IrModel::from_parts(
        "top".into(),
        1,
        IrModelParts {
            signals,
            processes,
            spawns,
            ..IrModelParts::default()
        },
    )
    .unwrap();
    ir.vpi_catalog = false;
    let mut model = ExecutionModel::lower(ir).unwrap();
    model.prune_member_dependencies();
    model
        .processes()
        .iter()
        .map(|process| {
            let ExecutionTerminator::Suspend {
                trigger: TriggerPlan::Signals(reads),
                ..
            } = &process.blocks[0].terminator
            else {
                panic!("a sensitivity loop");
            };
            let IrShape::SensLoop { reads: shape } =
                &model.ir().processes[process.semantic_process].shape
            else {
                panic!("a sensitivity loop shape");
            };
            assert_eq!(reads, shape);
            reads.clone()
        })
        .collect()
}

#[test]
fn a_member_drops_what_its_evaluation_does_not_read() {
    assert_eq!(
        dependencies(vec![
            // x = a, once (1 ? a : b).
            driver("px", &[A, B], vec![assign(X, A)]),
            // always_comb y = b, once (0 ? a : b).
            always_comb("py", &[A, B], vec![assign(Y, B)]),
        ]),
        [sensitive_to(&[A]), sensitive_to(&[B])]
    );
}

#[test]
fn a_signal_stored_whole_before_it_is_read_carries_nothing() {
    // always_comb begin y = a; x = y; end, once with a branch on b.
    assert_eq!(
        dependencies(vec![always_comb(
            "p",
            &[A, B],
            vec![assign(Y, A), assign(X, Y)],
        )]),
        [sensitive_to(&[A])]
    );
}

#[test]
fn a_value_carried_from_the_last_evaluation_keeps_every_dependency() {
    assert_eq!(
        dependencies(vec![
            // always_comb begin x = y; y = a; end: x is y of the last evaluation.
            always_comb("pa", &[A, B], vec![assign(X, Y), assign(Y, A)]),
            // always_comb y = y: what it stores, it read first.
            always_comb("pb", &[A, B], vec![assign(Y, Y)]),
        ]),
        [sensitive_to(&[A, B]), sensitive_to(&[A, B])]
    );
}
