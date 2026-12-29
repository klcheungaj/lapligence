use crate::sim::execution::ExecutionModel;
use crate::sim::ir::{
    IrCallExpr, IrDependency, IrDepth, IrDisplayRadix, IrEdge, IrExpr, IrExprKind, IrFunc, IrLhs,
    IrModel, IrModelParts, IrProcess, IrProcessKind, IrShape, IrSignal, IrStmt, IrSysFunc,
    IrTimeKind, IrType, IrUniquePriorityCheck, IrWaitSrc,
};
use crate::sim::semantic::Origin;

const A: usize = 1;
const B: usize = 2;
const X: usize = 3;
const Y: usize = 4;
/// An 8-bit signal; the others have one bit.
const W: usize = 5;
/// Signal 0 is the clock.
const NAMES: [&str; 6] = ["clk", "a", "b", "x", "y", "w"];

fn width(signal: usize) -> u32 {
    if signal == W {
        8
    } else {
        1
    }
}

fn read(signal: usize) -> IrExpr {
    IrExpr::new(IrExprKind::SigRead(signal), width(signal), false, None)
}

/// `w[left:right]`.
fn select(left: i64, right: i64) -> IrExpr {
    IrExpr::new(
        IrExprKind::PartSel {
            base: Box::new(read(W)),
            left,
            right,
        },
        (left - right + 1) as u32,
        false,
        None,
    )
}

fn assign(target: usize, rhs: IrExpr, nba: bool) -> IrStmt {
    IrStmt::Assign {
        lhs: IrLhs::Whole(target),
        rhs,
        nba,
    }
}

fn posedge_clk() -> IrStmt {
    IrStmt::WaitEvents {
        specs: vec![(IrWaitSrc::Sig("clk".to_owned()), IrEdge::Posedge)],
        refresh: false,
        gate_at_write: false,
    }
}

fn scalar(signal: usize) -> IrDependency {
    IrDependency::scalar(NAMES[signal])
}

/// `always @(posedge clk) body`, storing into `targets` and reading `reads`
/// (the read set lowering records for a member).
fn clocked(name: &str, targets: &[usize], reads: &[usize], body: Vec<IrStmt>) -> IrProcess {
    let mut statements = vec![posedge_clk()];
    statements.extend(body);
    let mut process = IrProcess::new_with_kind_and_writes(
        name.to_owned(),
        format!("top.{name}"),
        IrProcessKind::Always,
        IrShape::Loop,
        targets.iter().map(|&signal| scalar(signal)).collect(),
        Vec::new(),
        statements,
        Origin::Synthetic {
            reason: "domain skip test".to_owned(),
        },
    );
    process.set_armed(true);
    process.member_reads = Some(reads.iter().map(|&signal| scalar(signal)).collect());
    process
}

/// `initial body`, storing into `targets`.
fn initial(name: &str, targets: &[usize], body: Vec<IrStmt>) -> IrProcess {
    IrProcess::new_with_kind_and_writes(
        name.to_owned(),
        format!("top.{name}"),
        IrProcessKind::Initial,
        IrShape::RunOnce,
        targets.iter().map(|&signal| scalar(signal)).collect(),
        Vec::new(),
        body,
        Origin::Synthetic {
            reason: "domain skip test".to_owned(),
        },
    )
}

/// The model of `processes` and `funcs`, its parts changed by `edit` before
/// validation and the model by `edit_model` after it, with the skippable
/// members marked.
fn model(
    processes: Vec<IrProcess>,
    funcs: Vec<IrFunc>,
    edit: impl FnOnce(&mut IrModelParts),
    edit_model: impl FnOnce(&mut IrModel),
) -> ExecutionModel {
    let signals = NAMES
        .iter()
        .enumerate()
        .map(|(signal, name)| {
            IrSignal::new(
                (*name).to_owned(),
                None,
                IrType::packed(width(signal), false).unwrap(),
                None,
            )
            .unwrap()
        })
        .collect();
    let spawns = processes
        .iter()
        .map(|process| process.c_name().to_owned())
        .collect();
    let mut parts = IrModelParts {
        signals,
        processes,
        spawns,
        funcs,
        ..IrModelParts::default()
    };
    edit(&mut parts);
    let mut ir = IrModel::from_parts("top".into(), 1, parts).unwrap();
    // The catalog is the default of a constructed model.
    ir.vpi_catalog = false;
    edit_model(&mut ir);
    let mut model = ExecutionModel::lower(ir).unwrap();
    model.mark_skippable_members();
    model
}

/// What each process of `processes`, in order, watches when its idle turns
/// may be skipped.
/// The read sets of `processes` (none for a process that may not skip), with an
/// `initial` procedure appended that stores into every signal but the clock that no
/// process of `processes` names as a target: storage nothing stores into stays out of
/// a read set.
fn skips_with(
    mut processes: Vec<IrProcess>,
    funcs: Vec<IrFunc>,
    edit: impl FnOnce(&mut IrModelParts),
) -> Vec<Option<Vec<IrDependency>>> {
    let count = processes.len();
    let inputs = (A..NAMES.len())
        .filter(|&signal| {
            !processes
                .iter()
                .any(|process| process.writes.contains(&scalar(signal)))
        })
        .collect::<Vec<_>>();
    let stores = inputs
        .iter()
        .map(|&signal| {
            let zero = IrExpr::new(
                IrExprKind::Const(crate::sim::ir::IrConst::integral_default(
                    width(signal),
                    false,
                )),
                width(signal),
                false,
                None,
            );
            assign(signal, zero, false)
        })
        .collect();
    processes.push(initial("inputs", &inputs, stores));
    let model = model(processes, funcs, edit, |_| {});
    let domains = model.domains();
    let mut skips = model
        .processes()
        .iter()
        .map(|process| domains.skip_reads(process).map(<[IrDependency]>::to_vec))
        .collect::<Vec<_>>();
    assert_eq!(domains.skippable(), skips.iter().flatten().count());
    skips.truncate(count);
    skips
}

fn skips(processes: Vec<IrProcess>) -> Vec<Option<Vec<IrDependency>>> {
    skips_with(processes, Vec::new(), |_| {})
}

/// `always @(posedge clk) x <= a;`
fn register() -> IrProcess {
    clocked("register", &[X], &[A], vec![assign(X, read(A), true)])
}

fn time() -> IrExpr {
    IrExpr::new(
        IrExprKind::SysFunc(Box::new(IrSysFunc::Time {
            precision_fs: 1,
            unit_fs: 1,
            kind: IrTimeKind::Time,
        })),
        64,
        false,
        None,
    )
}

#[test]
fn a_member_watches_what_it_reads_but_not_what_it_alone_assigns() {
    assert_eq!(
        skips(vec![
            register(),
            // always @(posedge clk) y = a; with a stale or extra name among
            // the walk's reads, which only the body's reads replace.
            clocked("private", &[Y], &[A, Y, B], vec![assign(Y, read(A), false)]),
            // The testbench drives the inputs with ordinary assignments.
            initial("drive", &[A, B], vec![assign(A, read(B), false)]),
        ]),
        [Some(vec![scalar(A)]), Some(vec![scalar(A)]), None]
    );
}

#[test]
fn a_signal_read_only_through_constant_selects_is_watched_over_their_bits() {
    let range = |lsb: u32, width: u32| IrDependency::PackedRange {
        storage: Box::new(scalar(W)),
        lsb,
        width,
    };
    let mut ranges = clocked("ranges", &[X], &[], vec![assign(X, select(3, 3), true)]);
    ranges.member_reads = Some(vec![range(3, 1)]);
    // The walk's whole dependency, or a whole read in the body, watches it all.
    let mut hinted_whole = clocked("hinted", &[Y], &[W], vec![assign(Y, select(2, 2), true)]);
    hinted_whole.member_reads = Some(vec![range(2, 1), scalar(W)]);
    let mut read_whole = clocked(
        "whole",
        &[A],
        &[],
        vec![IrStmt::If {
            cond: read(W),
            then_: vec![assign(A, select(1, 1), true)],
            els: None,
            check: IrUniquePriorityCheck::None,
        }],
    );
    read_whole.member_reads = Some(vec![range(1, 1)]);
    let mut outside = clocked("outside", &[B], &[], vec![assign(B, select(0, 0), true)]);
    outside.member_reads = Some(vec![range(7, 2)]);
    assert_eq!(
        skips(vec![ranges, hinted_whole, read_whole, outside]),
        [
            Some(vec![range(3, 1)]),
            Some(vec![scalar(W)]),
            Some(vec![scalar(W)]),
            Some(vec![scalar(W)]),
        ]
    );
}

#[test]
fn a_hidden_input_or_a_side_effect_keeps_a_member_running() {
    let display = IrStmt::Display {
        fmt: "%0d".to_owned(),
        args: vec![(read(A), false)],
        newline: true,
        default_radix: IrDisplayRadix::Decimal,
    };
    let unique = IrStmt::If {
        cond: read(A),
        then_: vec![assign(Y, read(B), true)],
        els: None,
        check: IrUniquePriorityCheck::Unique(Origin::Synthetic {
            reason: "domain skip test".to_owned(),
        }),
    };
    assert_eq!(
        skips(vec![
            register(),
            // if ($time > 60) y <= a;
            clocked(
                "time",
                &[Y],
                &[A],
                vec![IrStmt::If {
                    cond: time(),
                    then_: vec![assign(Y, read(A), true)],
                    els: None,
                    check: IrUniquePriorityCheck::None,
                }],
            ),
            clocked("print", &[], &[A], vec![display]),
            clocked("unique", &[Y], &[A, B], vec![unique]),
        ]),
        [Some(vec![scalar(A)]), None, None, None]
    );
}

#[test]
fn a_target_another_process_assigns_keeps_both_writers_running() {
    assert_eq!(
        skips(vec![
            register(),
            clocked("second", &[X], &[B], vec![assign(X, read(B), true)]),
            clocked("reader", &[Y], &[X], vec![assign(Y, read(X), true)]),
        ]),
        [None, None, Some(vec![scalar(X)])]
    );
}

#[test]
fn a_write_outside_an_assignment_keeps_the_readers_running() {
    // release a; in a testbench process: the storage walk reports the
    // target of an override as no assignment's.
    assert_eq!(
        skips(vec![
            register(),
            clocked("other", &[Y], &[B], vec![assign(Y, read(B), true)]),
            initial(
                "release",
                &[A],
                vec![IrStmt::Release {
                    lhs: IrLhs::Whole(A)
                }]
            ),
        ]),
        [None, Some(vec![scalar(B)]), None]
    );
}

/// `mem[0]`, of the one-bit cells of array 0.
fn cell() -> IrExpr {
    IrExpr::new(
        IrExprKind::ArrayRead {
            arr: 0,
            indices: vec![zero()],
            elem_sel: crate::sim::ir::IrElemSel::Whole,
        },
        1,
        false,
        None,
    )
}

/// A one-bit constant.
fn bit() -> IrExpr {
    IrExpr::new(
        IrExprKind::Const(crate::sim::ir::IrConst::integral_default(1, false)),
        1,
        false,
        None,
    )
}

fn zero() -> IrExpr {
    IrExpr::new(
        IrExprKind::Const(crate::sim::ir::IrConst::integral_default(32, true)),
        32,
        false,
        None,
    )
}

/// `mem[0] <= value` (or `=`).
fn store_cell(value: IrExpr, nba: bool) -> IrStmt {
    IrStmt::Assign {
        lhs: IrLhs::ArrayElem {
            arr: 0,
            indices: vec![zero()],
            elem_sel: crate::sim::ir::IrElemSel::Whole,
        },
        rhs: value,
        nba,
    }
}

/// The skippable members of `processes`, with array 0 of two one-bit cells.
fn skips_with_array(processes: Vec<IrProcess>) -> Vec<Option<Vec<IrDependency>>> {
    skips_with_cells(2, processes)
}

/// The skippable members of `processes`, with array 0 of `cells` one-bit cells.
fn skips_with_cells(cells: i32, processes: Vec<IrProcess>) -> Vec<Option<Vec<IrDependency>>> {
    skips_with(processes, Vec::new(), |parts| {
        parts.arrays.push(
            crate::sim::ir::IrArray::new(
                "mem".to_owned(),
                "mem".to_owned(),
                1,
                false,
                vec![(0, cells - 1)],
            )
            .unwrap(),
        );
    })
}

/// `always @* b = mem[0];`: a dependency on the contents of array 0.
fn comb_reader() -> IrProcess {
    IrProcess::new_with_kind_and_writes(
        "comb".to_owned(),
        "top.comb".to_owned(),
        IrProcessKind::Comb,
        IrShape::SensLoop {
            reads: vec![IrDependency::ArrayContents(0)],
        },
        vec![scalar(B)],
        Vec::new(),
        vec![assign(B, cell(), false)],
        Origin::Synthetic {
            reason: "domain skip test".to_owned(),
        },
    )
}

#[test]
fn a_cell_read_watches_the_contents_of_an_array_initial_procedures_store() {
    // always @(posedge clk) x <= mem[0];
    // initial mem[0] = 0;
    let reader = clocked("reader", &[X], &[], vec![assign(X, cell(), true)]);
    let first = initial("first", &[], vec![store_cell(bit(), false)]);
    assert_eq!(
        skips_with_array(vec![reader, first])[0],
        Some(vec![IrDependency::ArrayContents(0)])
    );
}

/// `mem[a]`: a cell of array 0 at a run-time index.
fn cell_at_a() -> IrExpr {
    IrExpr::new(
        IrExprKind::ArrayRead {
            arr: 0,
            indices: vec![read(A)],
            elem_sel: crate::sim::ir::IrElemSel::Whole,
        },
        1,
        false,
        None,
    )
}

/// A 32-bit constant index.
fn index(value: u64) -> IrExpr {
    IrExpr::new(
        IrExprKind::Const(
            crate::sim::ir::IrConst::packed(vec![value], vec![0], vec![0], 32, false, None)
                .unwrap(),
        ),
        32,
        false,
        None,
    )
}

/// `mem[cell]`.
fn cell_of(cell: u64) -> IrExpr {
    IrExpr::new(
        IrExprKind::ArrayRead {
            arr: 0,
            indices: vec![index(cell)],
            elem_sel: crate::sim::ir::IrElemSel::Whole,
        },
        1,
        false,
        None,
    )
}

/// `mem[cell] <= value`.
fn store_cell_of(cell: u64, value: IrExpr) -> IrStmt {
    IrStmt::Assign {
        lhs: IrLhs::ArrayElem {
            arr: 0,
            indices: vec![index(cell)],
            elem_sel: crate::sim::ir::IrElemSel::Whole,
        },
        rhs: value,
        nba: true,
    }
}

#[test]
fn an_array_a_running_process_stores_is_watched_by_its_marker_or_cell_by_cell() {
    // always @(posedge clk) x <= mem[a];
    // always @(posedge clk) mem[0] <= y;
    let reader = || clocked("reader", &[X], &[A], vec![assign(X, cell_at_a(), true)]);
    let writer = || clocked("writer", &[], &[Y], vec![store_cell(read(Y), true)]);
    // A marker would cost every store of the writer: the reader watches the cells.
    // The writer reads no cell, so its array does not join its set.
    let cells = (0..2).map(|index| IrDependency::ArrayElement { array: 0, index });
    assert_eq!(
        skips_with_array(vec![reader(), writer()]),
        [
            Some(std::iter::once(scalar(A)).chain(cells).collect()),
            Some(vec![scalar(Y)]),
        ]
    );
    // Too many cells to watch one by one.
    assert_eq!(
        skips_with_cells(65, vec![reader(), writer()]),
        [None, Some(vec![scalar(Y)])]
    );
    // A process that waits on the contents keeps the marker anyway.
    let contents = Some(vec![scalar(A), IrDependency::ArrayContents(0)]);
    assert_eq!(
        skips_with_cells(65, vec![reader(), writer(), comb_reader()])[..2],
        [contents.clone(), Some(vec![scalar(Y)])]
    );
    // A second process storing its cells keeps the writer running.
    let first = initial("first", &[], vec![store_cell(bit(), false)]);
    assert_eq!(
        skips_with_cells(65, vec![reader(), writer(), comb_reader(), first])[..2],
        [contents, None]
    );
}

#[test]
fn constant_cells_are_watched_and_assigned_one_by_one() {
    // always @(posedge clk) x <= mem[1];
    // always @(posedge clk) mem[1] <= y;  always @(posedge clk) mem[2] <= mem[1];
    let reader = || clocked("reader", &[X], &[], vec![assign(X, cell_of(1), true)]);
    let first = || clocked("first", &[], &[Y], vec![store_cell_of(1, read(Y))]);
    let second = || clocked("second", &[], &[], vec![store_cell_of(2, cell_of(1))]);
    let one = || Some(vec![IrDependency::ArrayElement { array: 0, index: 1 }]);
    // Each cell has one writer, so both writers skip; the readers of cell 1 watch it
    // alone, also in an array too large to watch cell by cell.
    for cells in [4, 65, 4096] {
        assert_eq!(
            skips_with_cells(cells, vec![reader(), first(), second()]),
            [one(), Some(vec![scalar(Y)]), one()]
        );
    }
    // Cell 3 is never stored: a reader of it watches nothing of the array.
    let constant = clocked("constant", &[X], &[], vec![assign(X, cell_of(3), true)]);
    assert_eq!(
        skips_with_cells(4, vec![constant, first()])[0],
        Some(Vec::new())
    );
    // A process that waits on the contents leaves a constant-cell reader its cell.
    assert_eq!(
        skips_with_cells(65, vec![reader(), first(), comb_reader()])[..2],
        [one(), Some(vec![scalar(Y)])]
    );
    // A second writer of cell 1 keeps both of its writers running.
    let again = clocked("again", &[], &[], vec![store_cell_of(1, bit())]);
    assert_eq!(
        skips_with_cells(4, vec![reader(), first(), second(), again]),
        [one(), None, one(), None]
    );
    // A store at a run-time index makes every cell's writer unknown.
    let anywhere = clocked(
        "anywhere",
        &[],
        &[A],
        vec![IrStmt::Assign {
            lhs: IrLhs::ArrayElem {
                arr: 0,
                indices: vec![read(A)],
                elem_sel: crate::sim::ir::IrElemSel::Whole,
            },
            rhs: bit(),
            nba: true,
        }],
    );
    assert_eq!(
        skips_with_cells(4, vec![reader(), first(), second(), anywhere])[..3],
        [one(), None, None]
    );
}

#[test]
fn storage_nothing_stores_into_stays_out_of_a_read_set() {
    // always @(posedge clk) x <= a & mem[0]; with neither `a` nor `mem` stored.
    let reader = clocked(
        "reader",
        &[X],
        &[A],
        vec![assign(
            X,
            IrExpr::new(
                IrExprKind::Bin {
                    op: crate::sim::ir::IrBinOp::BitAnd,
                    a: Box::new(read(A)),
                    b: Box::new(cell()),
                },
                1,
                false,
                None,
            ),
            true,
        )],
    );
    // The helper's `initial` procedure stores into `a`; a model without it.
    let model = model(
        vec![reader],
        Vec::new(),
        |parts| {
            parts.arrays.push(
                crate::sim::ir::IrArray::new(
                    "mem".to_owned(),
                    "mem".to_owned(),
                    1,
                    false,
                    vec![(0, 1)],
                )
                .unwrap(),
            );
        },
        |_| {},
    );
    let reads = model
        .domains()
        .skip_reads(&model.processes()[0])
        .map(<[IrDependency]>::to_vec);
    assert_eq!(reads, Some(Vec::new()));
}

#[test]
fn a_call_skips_only_with_a_callee_that_reads_storage_and_locals() {
    let ret = |value: IrExpr| IrStmt::Return {
        value: Some(Box::new(value)),
    };
    let function = |name: &str, value: IrExpr| {
        IrFunc::new(
            name.to_owned(),
            Some(IrType::packed(1, false).unwrap()),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![ret(value)],
        )
    };
    let call = |f: usize| {
        IrExpr::new(
            IrExprKind::CallFn(Box::new(IrCallExpr::new(
                f,
                Vec::new(),
                IrDepth::PROC,
                false,
            ))),
            1,
            false,
            None,
        )
    };
    assert_eq!(
        skips_with(
            vec![
                clocked("pure", &[X], &[A], vec![assign(X, call(0), true)]),
                clocked("clock", &[Y], &[A], vec![assign(Y, call(1), true)]),
            ],
            vec![function("pure_f", read(A)), function("time_f", time())],
            |_| {},
        ),
        [Some(vec![scalar(A)]), None]
    );
}

#[test]
fn a_model_with_writers_the_storage_walk_does_not_see_skips_nothing() {
    let skippable = |free: bool| {
        model(
            vec![register()],
            Vec::new(),
            |_| {},
            |ir| {
                if free {
                    // A checker's free variable takes values no statement assigns.
                    ir.free_variables.push(A);
                }
            },
        )
        .domains()
        .skippable()
    };
    assert_eq!(skippable(false), 1);
    assert_eq!(skippable(true), 0);
}

/// The read sets of `processes` in a model where `w` is a net alias view of
/// one group (bound bit by bit after validation, as lowering leaves a port
/// bound to a constant select).
fn skips_with_view(processes: Vec<IrProcess>) -> Vec<Option<Vec<IrDependency>>> {
    let count = processes.len();
    let model = model(
        processes,
        Vec::new(),
        |_| {},
        |ir| {
            ir.net_groups.push(crate::sim::ir::IrNetGroup {
                c_name: "g_net_0".to_owned(),
                width: width(W),
                signed: false,
                kind: crate::sim::ir::IrNetKind::Wire,
                n_drivers: 1,
                driver_strengths: vec![(6, 6)],
                propagation_delay: None,
                propagation_segments: Vec::new(),
                starts_unknown: false,
                driven_runs: Vec::new(),
                runtime_delay: false,
                strength_view: None,
                silent_slots: 0,
                plain: false,
                stored_cell: None,
            });
            ir.signals[W].net_alias = (0..width(W))
                .map(|bit| crate::sim::ir::IrNetAliasBinding {
                    group: 0,
                    slot: 0,
                    signal_bit: bit,
                    group_bit: bit,
                })
                .collect();
        },
    );
    let domains = model.domains();
    let mut skips = model
        .processes()
        .iter()
        .map(|process| domains.skip_reads(process).map(<[IrDependency]>::to_vec))
        .collect::<Vec<_>>();
    skips.truncate(count);
    skips
}

fn view() -> IrDependency {
    IrDependency::scalar(format!("llg_net_alias_{W}.visible"))
}

#[test]
fn a_net_alias_view_is_watched_at_its_visible_cell() {
    let range = |lsb: u32, width: u32| IrDependency::PackedRange {
        storage: Box::new(view()),
        lsb,
        width,
    };
    // always @(posedge clk) x <= w; with nothing assigning `w`: its nets
    // change it, so it is watched all the same.
    let whole = clocked("whole", &[X], &[W], vec![assign(X, read(W), true)]);
    // always @(posedge clk) y <= w[2:1]; the walk names the view's bits.
    let mut ranged = clocked("ranged", &[Y], &[], vec![assign(Y, select(2, 1), true)]);
    ranged.member_reads = Some(vec![range(1, 2)]);
    // A force and a release of the view force its nets, which refresh it.
    let release = initial(
        "release",
        &[],
        vec![IrStmt::Release {
            lhs: IrLhs::Part(W, 3, 0, false),
        }],
    );
    assert_eq!(
        skips_with_view(vec![whole, ranged, release]),
        [Some(vec![view()]), Some(vec![range(1, 2)]), None]
    );
}

#[test]
fn a_view_whose_own_storage_is_stored_keeps_its_readers_running() {
    let reader = || clocked("reader", &[X], &[W], vec![assign(X, read(W), true)]);
    // An assignment, or a store outside one: an output actual of a call.
    let assigned = initial("assigned", &[W], vec![assign(W, read(A), false)]);
    assert_eq!(skips_with_view(vec![reader(), assigned]), [None, None]);
    let address = initial(
        "address",
        &[],
        vec![IrStmt::Assign {
            lhs: IrLhs::WholeRef {
                addr: format!("&{}", NAMES[W]),
                width: width(W),
                signed: false,
                two_state: false,
                shortreal: false,
            },
            rhs: read(A),
            nba: false,
        }],
    );
    assert_eq!(skips_with_view(vec![reader(), address]), [None, None]);
}
