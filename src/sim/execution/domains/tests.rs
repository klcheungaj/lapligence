use super::*;
use crate::sim::execution::ExecutionModel;
use crate::sim::ir::{
    IrDelay, IrDisplayRadix, IrEdge, IrExpr, IrExprKind, IrModelParts, IrProcess, IrSignal, IrType,
    IrUniquePriorityCheck,
};
use crate::sim::semantic::Origin;

const CLK: usize = 0;
const A: usize = 1;
const X: usize = 2;
const Y: usize = 3;
const Z: usize = 4;
const NAMES: [&str; 5] = ["clk", "a", "x", "y", "z"];

fn read(signal: usize) -> IrExpr {
    IrExpr::new(IrExprKind::SigRead(signal), 1, false, None)
}

fn assign(target: usize, source: usize, nba: bool) -> IrStmt {
    IrStmt::Assign {
        lhs: IrLhs::Whole(target),
        rhs: read(source),
        nba,
    }
}

fn display(source: usize) -> IrStmt {
    IrStmt::Display {
        fmt: "%0d".to_owned(),
        args: vec![(read(source), false)],
        newline: true,
        default_radix: IrDisplayRadix::Decimal,
    }
}

fn edge(signal: usize, edge: IrEdge) -> IrStmt {
    IrStmt::WaitEvents {
        specs: vec![(IrWaitSrc::Sig(NAMES[signal].to_owned()), edge)],
        refresh: false,
        gate_at_write: false,
    }
}

fn posedge_clk() -> IrStmt {
    edge(CLK, IrEdge::Posedge)
}

/// The written set the lowering gives a process that stores into `targets`.
fn writes(targets: &[usize]) -> Vec<IrDependency> {
    targets
        .iter()
        .map(|&signal| IrDependency::scalar(NAMES[signal]))
        .collect()
}

/// `always @(e) s`: an `always` procedure started first (T0-D2) whose loop
/// body is `body`, which stores into `targets`.
fn clocked(name: &str, targets: &[usize], body: Vec<IrStmt>) -> IrProcess {
    let mut process = IrProcess::new_with_kind_and_writes(
        name.to_owned(),
        format!("top.{name}"),
        IrProcessKind::Always,
        IrShape::Loop,
        writes(targets),
        Vec::new(),
        body,
        Origin::Synthetic {
            reason: "clock domain test".to_owned(),
        },
    );
    process.set_armed(true);
    process
}

fn model(processes: Vec<IrProcess>, vpi_catalog: bool) -> ExecutionModel {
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
    ir.vpi_catalog = vpi_catalog;
    ExecutionModel::lower(ir).unwrap()
}

/// Whether each process of `processes`, in order, is a member.
fn members(processes: Vec<IrProcess>) -> Vec<bool> {
    let model = model(processes, false);
    let domains = model.domains();
    let members = model
        .processes()
        .iter()
        .map(|process| domains.is_member(process))
        .collect::<Vec<_>>();
    assert_eq!(
        domains.members(),
        members.iter().filter(|member| **member).count()
    );
    members
}

#[test]
fn nonblocking_registers_and_prints_on_one_edge_are_members() {
    assert_eq!(
        members(vec![
            // always @(posedge clk) x <= a;
            clocked("p0", &[X], vec![posedge_clk(), assign(X, A, true)]),
            // always @(posedge clk) begin y <= x; $display(x); end
            clocked(
                "p1",
                &[Y],
                vec![
                    posedge_clk(),
                    IrStmt::Block(vec![assign(Y, X, true), display(X)]),
                ],
            ),
            // always @(negedge clk or posedge a) if (a) z <= 0; else z <= y;
            clocked(
                "p2",
                &[Z],
                vec![
                    IrStmt::WaitEvents {
                        specs: vec![
                            (IrWaitSrc::Sig("clk".to_owned()), IrEdge::Negedge),
                            (IrWaitSrc::Sig("a".to_owned()), IrEdge::Posedge),
                        ],
                        refresh: false,
                        gate_at_write: false,
                    },
                    IrStmt::If {
                        cond: read(A),
                        then_: vec![assign(Z, A, true)],
                        els: Some(vec![assign(Z, Y, true)]),
                        check: IrUniquePriorityCheck::None,
                    },
                ],
            ),
        ]),
        [true, true, true]
    );
}

#[test]
fn a_blocking_store_only_its_own_process_reads_is_private() {
    // always @(posedge clk) begin y = a; x <= y; end
    assert_eq!(
        members(vec![clocked(
            "p0",
            &[X, Y],
            vec![posedge_clk(), assign(Y, A, false), assign(X, Y, true)],
        )]),
        [true]
    );
}

#[test]
fn a_blocking_store_another_process_reads_or_writes_keeps_the_writer_out() {
    assert_eq!(
        members(vec![
            // always @(posedge clk) y = a;   -- read by p1
            clocked("p0", &[Y], vec![posedge_clk(), assign(Y, A, false)]),
            // always @(posedge clk) x <= y;
            clocked("p1", &[X], vec![posedge_clk(), assign(X, Y, true)]),
            // always @(posedge clk) z = a;   -- also written by p3
            clocked("p2", &[Z], vec![posedge_clk(), assign(Z, A, false)]),
            // always @(negedge clk) z <= x;
            clocked(
                "p3",
                &[Z],
                vec![edge(CLK, IrEdge::Negedge), assign(Z, X, true)]
            ),
        ]),
        [false, true, true, true]
    );
    assert_eq!(
        members(vec![
            // always @(posedge clk) z = a;
            clocked("p0", &[Z], vec![posedge_clk(), assign(Z, A, false)]),
            // always @(negedge clk) z = x;
            clocked(
                "p1",
                &[Z],
                vec![edge(CLK, IrEdge::Negedge), assign(Z, X, false)]
            ),
        ]),
        [false, false]
    );
}

#[test]
fn a_store_through_a_call_keeps_the_process_out() {
    // The lowering's written set names z, which the body never stores into:
    // a called function does.
    assert_eq!(
        members(vec![clocked(
            "p0",
            &[X, Z],
            vec![posedge_clk(), assign(X, A, true)],
        )]),
        [false]
    );
}

#[test]
fn only_a_started_first_module_always_procedure_is_a_member() {
    let body = || vec![posedge_clk(), assign(X, A, true)];
    let mut unarmed = clocked("unarmed", &[X], body());
    unarmed.set_armed(false);
    let mut initial = clocked("initial", &[X], body());
    initial.kind = IrProcessKind::Initial;
    let mut checker = clocked("checker", &[X], body());
    checker.set_checker(true);
    let mut program = clocked("program", &[X], body());
    program.set_program(Some(1));
    let mut once = clocked("once", &[X], body());
    once.shape = IrShape::RunOnce;
    assert_eq!(
        members(vec![unarmed, initial, checker, program, once]),
        [false; 5]
    );
}

#[test]
fn only_a_plain_edge_list_over_signals_at_the_loop_head_qualifies() {
    let wait = |refresh: bool, gate_at_write: bool| IrStmt::WaitEvents {
        specs: vec![(IrWaitSrc::Sig("clk".to_owned()), IrEdge::Posedge)],
        refresh,
        gate_at_write,
    };
    assert_eq!(
        members(vec![
            clocked("refresh", &[X], vec![wait(true, false), assign(X, A, true)]),
            clocked("gated", &[X], vec![wait(false, true), assign(X, A, true)]),
            // The control is not the first statement.
            clocked(
                "late",
                &[X],
                vec![assign(X, A, true), posedge_clk(), assign(X, A, true)],
            ),
            // @(clk) is a change list, which qualifies.
            clocked(
                "any",
                &[X],
                vec![edge(CLK, IrEdge::Any), assign(X, A, true)]
            ),
        ]),
        [false, false, false, true]
    );
}

#[test]
fn another_suspension_or_a_service_keeps_the_process_out() {
    assert_eq!(
        members(vec![
            clocked(
                "delay",
                &[X],
                vec![
                    posedge_clk(),
                    IrStmt::Delay {
                        ticks: IrDelay::Constant(1),
                    },
                    assign(X, A, true),
                ],
            ),
            clocked(
                "wait",
                &[X],
                vec![posedge_clk(), assign(X, A, true), edge(A, IrEdge::Any)],
            ),
            clocked("finish", &[X], vec![posedge_clk(), IrStmt::Finish]),
            clocked(
                "member",
                &[Y],
                vec![posedge_clk(), assign(Y, A, true), IrStmt::Nop],
            ),
        ]),
        [false, false, false, true]
    );
}

#[test]
fn a_model_with_the_vpi_catalog_has_no_members() {
    let model = model(
        vec![clocked("p0", &[X], vec![posedge_clk(), assign(X, A, true)])],
        true,
    );
    assert_eq!(model.domains().members(), 0);
    assert!(!model.domains().is_member(&model.processes()[0]));
}
