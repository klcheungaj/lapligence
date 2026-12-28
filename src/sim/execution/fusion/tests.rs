use super::*;
use crate::sim::execution::ExecutionModel;
use crate::sim::ir::{IrBinOp, IrDependency, IrModelParts, IrProcess, IrShape, IrSignal, IrType};

const A: usize = 0;
const B: usize = 1;
const X: usize = 2;
const Y: usize = 3;
const Z: usize = 4;
const NAMES: [&str; 5] = ["a", "b", "x", "y", "z"];

fn read(signal: usize) -> IrExpr {
    IrExpr::new(IrExprKind::SigRead(signal), 8, false, None)
}

fn assign(target: usize, rhs: IrExpr) -> IrStmt {
    IrStmt::Assign {
        lhs: IrLhs::Whole(target),
        rhs,
        nba: false,
    }
}

/// `left ^ right`.
fn xor(left: usize, right: usize) -> IrExpr {
    IrExpr::new(
        IrExprKind::Bin {
            op: IrBinOp::BitXor,
            a: Box::new(read(left)),
            b: Box::new(read(right)),
        },
        8,
        false,
        None,
    )
}

/// The continuous assignment `target = rhs` of instance `instance`, sensitive to `reads`.
fn driver(
    name: &str,
    instance: Option<u32>,
    target: usize,
    rhs: IrExpr,
    reads: &[usize],
) -> IrProcess {
    let mut process = IrProcess::new(
        name.to_owned(),
        format!("top.{name}"),
        IrShape::SensLoop {
            reads: reads
                .iter()
                .map(|&signal| IrDependency::scalar(NAMES[signal]))
                .collect(),
        },
        Vec::new(),
        vec![assign(target, rhs)],
    )
    .into_continuous_assignment();
    process.set_instance(instance);
    process
}

fn copy(name: &str, target: usize, source: usize) -> IrProcess {
    driver(name, Some(1), target, read(source), &[source])
}

/// `processes` lowered; `types` gives a signal another type than 8-bit unsigned.
fn model_with(
    processes: Vec<IrProcess>,
    types: &[(usize, IrType)],
    observed: fn(&mut IrModel),
) -> ExecutionModel {
    let signals = NAMES
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let ty = types
                .iter()
                .find(|(signal, _)| *signal == index)
                .map_or_else(|| IrType::packed(8, false).unwrap(), |(_, ty)| *ty);
            IrSignal::new((*name).to_owned(), None, ty, None).unwrap()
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
    // A model built from parts keeps the VPI catalog until the driver decides.
    ir.vpi_catalog = false;
    observed(&mut ir);
    ExecutionModel::lower(ir).unwrap()
}

fn model(processes: Vec<IrProcess>) -> ExecutionModel {
    model_with(processes, &[], |_| {})
}

/// The outcome of each process, in process order (`None` for a process that is no member).
fn outcomes(model: &ExecutionModel) -> Vec<Option<Outcome>> {
    let census = MemberFusion::census(model.ir(), model.processes(), model.combinational());
    (0..model.processes().len())
        .map(|process| {
            census
                .iter()
                .find(|entry| entry.process == process)
                .map(|entry| entry.outcome)
        })
        .collect()
}

fn fusion(model: &ExecutionModel) -> MemberFusion {
    MemberFusion::of(model.ir(), model.processes(), model.combinational())
}

/// `a ^ b` of two expressions.
fn xor_of(a: IrExpr, b: IrExpr) -> IrExpr {
    IrExpr::new(
        IrExprKind::Bin {
            op: IrBinOp::BitXor,
            a: Box::new(a),
            b: Box::new(b),
        },
        8,
        false,
        None,
    )
}

fn local(name: &str) -> IrExpr {
    IrExpr::new(IrExprKind::LocalRead(name.to_owned()), 8, false, None)
}

#[test]
fn intermediates_read_by_one_member_of_their_instance_join_its_group() {
    // x = a ^ b; y = x; z = y ^ a: z, read by nothing, roots a group of all three.
    let model = model(vec![
        driver("px", Some(1), X, xor(A, B), &[A, B]),
        copy("py", Y, X),
        driver("pz", Some(1), Z, xor(Y, A), &[Y, A]),
    ]);
    assert_eq!(
        outcomes(&model),
        [
            Some(Outcome::Absorbed { root: 2 }),
            Some(Outcome::Absorbed { root: 2 }),
            Some(Outcome::Root),
        ]
    );
    let fusion = fusion(&model);
    assert_eq!(fusion.root_of(0), Some(2));
    assert_eq!(fusion.root_of(1), Some(2));
    assert_eq!(fusion.root_of(2), None);
    assert_eq!(fusion.absorbed(), 2);
    // z = (a ^ b) ^ a: each intermediate is read once, so its value stands at the read.
    assert_eq!(
        fusion.fused_body(2),
        Some(&[assign(Z, xor_of(xor(A, B), read(A)))][..])
    );
    assert_eq!(fusion.fused_body(0), None);
    assert_eq!(fusion.fused_body(1), None);
}

#[test]
fn an_intermediate_read_twice_is_computed_once_into_a_local() {
    // x = a; y = x; z = x ^ y: x is read by y and by z.
    let model = model(vec![
        copy("px", X, A),
        copy("py", Y, X),
        driver("pz", Some(1), Z, xor(X, Y), &[X, Y]),
    ]);
    let census = MemberFusion::census(model.ir(), model.processes(), model.combinational());
    assert!(census[0].internal);
    assert_eq!(census[0].readers, [1, 2]);
    assert_eq!(census[0].outcome, Outcome::Absorbed { root: 2 });
    let local_x = IrStmt::DeclLocal {
        name: "__llg_fuse_0".to_owned(),
        width: 8,
        signed: false,
        init: Some(Box::new(read(A))),
        two_state: false,
    };
    assert_eq!(
        fusion(&model).fused_body(2),
        Some(
            &[
                local_x,
                assign(Z, xor_of(local("__llg_fuse_0"), local("__llg_fuse_0")))
            ][..]
        )
    );
}

#[test]
fn readers_in_different_groups_keep_the_intermediate() {
    // x = a; y = x; z = x: y and z each root a group.
    let model = model(vec![copy("px", X, A), copy("py", Y, X), copy("pz", Z, X)]);
    assert_eq!(
        outcomes(&model),
        [
            Some(Outcome::Kept(Kept::ReaderGroups)),
            Some(Outcome::Kept(Kept::Unread)),
            Some(Outcome::Kept(Kept::Unread)),
        ]
    );
    assert_eq!(fusion(&model).absorbed(), 0);
}

#[test]
fn a_reader_of_another_instance_or_none_keeps_the_member() {
    let model = model(vec![
        copy("px", X, A),
        driver("py", Some(2), Y, read(X), &[X]),
        driver("pz", None, Z, read(B), &[B]),
    ]);
    assert_eq!(
        outcomes(&model),
        [
            Some(Outcome::Kept(Kept::OtherInstance)),
            Some(Outcome::Kept(Kept::Unread)),
            Some(Outcome::Kept(Kept::NoInstance)),
        ]
    );
}

#[test]
fn a_process_that_is_no_member_observes_the_output() {
    // initial $display(x) reads x outside the members.
    let display = IrProcess::new(
        "pd".to_owned(),
        "top.initial".to_owned(),
        IrShape::RunOnce,
        Vec::new(),
        vec![IrStmt::Display {
            fmt: "%0d".to_owned(),
            args: vec![(read(X), false)],
            newline: true,
            default_radix: crate::sim::ir::IrDisplayRadix::Decimal,
        }],
    );
    let model = model(vec![copy("px", X, A), copy("py", Y, X), display]);
    assert_eq!(outcomes(&model)[0], Some(Outcome::Kept(Kept::Observed)));
    assert_eq!(fusion(&model).absorbed(), 0);
}

#[test]
fn a_second_writer_keeps_the_member() {
    let model = model(vec![copy("px", X, A), copy("py", Y, X), copy("pw", X, B)]);
    assert_eq!(outcomes(&model)[0], Some(Outcome::Kept(Kept::SharedOutput)));
}

#[test]
fn a_loop_keeps_its_members() {
    // x = a ^ y; y = x: a loop through x and y.
    let model = model(vec![
        driver("px", Some(1), X, xor(A, Y), &[A, Y]),
        copy("py", Y, X),
    ]);
    assert_eq!(
        outcomes(&model),
        [
            Some(Outcome::Kept(Kept::Loop)),
            Some(Outcome::Kept(Kept::Loop)),
        ]
    );
}

#[test]
fn a_member_not_spawned_at_startup_joins_no_group() {
    // x = a; y = x, where x's driver is no startup spawn.
    let model = model_with(vec![copy("px", X, A), copy("py", Y, X)], &[], |ir| {
        ir.spawns.retain(|name| name != "px")
    });
    assert_eq!(outcomes(&model)[0], Some(Outcome::Kept(Kept::NoStart)));
    // Nor does one whose reader is none.
    let model = model_with(vec![copy("px", X, A), copy("py", Y, X)], &[], |ir| {
        ir.spawns.retain(|name| name != "py")
    });
    assert_eq!(outcomes(&model)[0], Some(Outcome::Kept(Kept::ReaderShape)));
}

#[test]
fn a_model_with_the_vpi_catalog_or_waveforms_keeps_every_member() {
    for observe in [
        (|ir: &mut IrModel| ir.vpi_catalog = true) as fn(&mut IrModel),
        |ir: &mut IrModel| ir.waveform = true,
    ] {
        let model = model_with(vec![copy("px", X, A), copy("py", Y, X)], &[], observe);
        assert_eq!(
            outcomes(&model),
            [
                Some(Outcome::Kept(Kept::ModelObserved)),
                Some(Outcome::Kept(Kept::ModelObserved)),
            ]
        );
        assert_eq!(fusion(&model).absorbed(), 0);
    }
}

#[test]
fn a_net_array_cell_is_read_through_its_array() {
    // x is cell 0 of net array `arr`: y reads it by name, and any reader of the array reaches
    // it by element, which the storage walk does not attribute to the cell.
    let model = model_with(vec![copy("px", X, A), copy("py", Y, X)], &[], |ir| {
        let mut array =
            crate::sim::ir::IrArray::new("G_arr".to_owned(), String::new(), 8, false, vec![(0, 0)])
                .unwrap();
        array.net = Some(crate::sim::ir::IrNetArray {
            stored: vec![(0, X)],
            ..Default::default()
        });
        ir.arrays.push(array);
        ir.signals[X].c_name = "G_arr[0]".to_owned();
        ir.processes[1].shape = IrShape::SensLoop {
            reads: vec![IrDependency::scalar("G_arr[0]")],
        };
    });
    assert_eq!(
        outcomes(&model),
        [
            Some(Outcome::Kept(Kept::Observed)),
            Some(Outcome::Kept(Kept::Unread)),
        ]
    );
    assert_eq!(fusion(&model).absorbed(), 0);
}

#[test]
fn the_absorbed_value_takes_the_output_type() {
    // x is 4-bit two-state: y reads x = a converted to 4 bits with X and Z as 0.
    let mut two_state = IrType::packed(4, false).unwrap();
    if let IrType::Packed {
        two_state: flag, ..
    } = &mut two_state
    {
        *flag = true;
    }
    let reader = IrExpr::new(IrExprKind::SigRead(X), 4, false, None);
    let model = model_with(
        vec![copy("px", X, A), driver("py", Some(1), Y, reader, &[X])],
        &[(X, two_state)],
        |_| {},
    );
    let fusion = fusion(&model);
    let [IrStmt::Assign { rhs, .. }] = fusion.fused_body(1).expect("y roots x's group") else {
        panic!("one assignment");
    };
    let IrExprKind::ToTwoState { a } = &rhs.kind else {
        panic!("two-state conversion: {rhs:?}");
    };
    assert_eq!((rhs.width, a.width), (4, 4));
    assert!(matches!(&a.kind, IrExprKind::Convert { a } if a.kind == IrExprKind::SigRead(A)));
}

#[test]
fn an_output_read_through_a_select_is_replaced_inside_it() {
    // y = x[3:0] reads x's value through a part select.
    let select = IrExpr::new(
        IrExprKind::PartSel {
            base: Box::new(read(X)),
            left: 3,
            right: 0,
        },
        4,
        false,
        None,
    );
    let model = model(vec![
        driver("px", Some(1), X, xor(A, B), &[A, B]),
        driver("py", Some(1), Y, select, &[X]),
    ]);
    let fusion = fusion(&model);
    let [IrStmt::Assign { rhs, .. }] = fusion.fused_body(1).expect("y roots x's group") else {
        panic!("one assignment");
    };
    assert!(matches!(&rhs.kind, IrExprKind::PartSel { base, .. } if **base == xor(A, B)));
}

#[test]
fn a_root_takes_intermediates_with_other_inputs() {
    // x = a; y = x ^ z; z = b: x and z both join y's group.
    let model = model(vec![
        copy("px", X, A),
        driver("py", Some(1), Y, xor(X, Z), &[X, Z]),
        copy("pz", Z, B),
    ]);
    assert_eq!(
        outcomes(&model),
        [
            Some(Outcome::Absorbed { root: 1 }),
            Some(Outcome::Root),
            Some(Outcome::Absorbed { root: 1 }),
        ]
    );
    assert_eq!(
        fusion(&model).fused_body(1),
        Some(&[assign(Y, xor(A, B))][..])
    );
}

#[test]
fn an_output_read_as_a_target_index_is_replaced_there() {
    // y[x] = a: the index reads x.
    let mut process = driver("py", Some(1), Y, read(A), &[X, A]);
    let low_bit = IrExpr::new(
        IrExprKind::PartSel {
            base: Box::new(read(A)),
            left: 0,
            right: 0,
        },
        1,
        false,
        None,
    );
    process.body = vec![IrStmt::Assign {
        lhs: IrLhs::Bit(Y, Box::new(read(X)), false),
        rhs: low_bit,
        nba: false,
    }];
    let model = model(vec![copy("px", X, B), process]);
    let fusion = fusion(&model);
    let [IrStmt::Assign { lhs, .. }] = fusion.fused_body(1).expect("y roots x's group") else {
        panic!("one assignment");
    };
    assert!(matches!(lhs, IrLhs::Bit(Y, index, _) if **index == read(B)));
}

#[test]
fn a_full_group_leaves_the_next_intermediate_to_root_its_own() {
    // s1 = s0; s2 = s1; ... a chain of `LLG_FUSE_GROUP_MEMBERS + 4` copies.
    let count = LLG_FUSE_GROUP_MEMBERS + 4;
    let signals = (0..=count)
        .map(|index| {
            IrSignal::new(
                format!("s{index}"),
                None,
                IrType::packed(8, false).unwrap(),
                None,
            )
            .unwrap()
        })
        .collect();
    let processes = (0..count)
        .map(|index| {
            let mut process = IrProcess::new(
                format!("p{index}"),
                format!("top.p{index}"),
                IrShape::SensLoop {
                    reads: vec![IrDependency::scalar(format!("s{index}"))],
                },
                Vec::new(),
                vec![assign(index + 1, read(index))],
            )
            .into_continuous_assignment();
            process.set_instance(Some(1));
            process
        })
        .collect::<Vec<IrProcess>>();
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
    let model = ExecutionModel::lower(ir).unwrap();
    let fusion = fusion(&model);
    let last = count - 1;
    // The last member roots the full group; the member before the group roots the rest.
    let first_full = count - LLG_FUSE_GROUP_MEMBERS;
    for process in 0..count {
        let expected = if process == last || process == first_full - 1 {
            None
        } else if process >= first_full {
            Some(last)
        } else {
            Some(first_full - 1)
        };
        assert_eq!(fusion.root_of(process), expected, "p{process}");
    }
    assert_eq!(
        fusion.fused_body(last),
        Some(&[assign(count, read(first_full))][..])
    );
    assert_eq!(
        fusion.fused_body(first_full - 1),
        Some(&[assign(first_full, read(0))][..])
    );
}

/// Sibling models: named packed signals of the given widths, and continuous assignments of
/// instance 1, each `(c name, source line, target, value, read signals)`: those of one line are
/// iterations of one statement of a generate loop.
fn sibling_model(
    signals: &[(&str, u32)],
    assignments: Vec<(String, u32, IrLhs, IrExpr, Vec<usize>)>,
    observed: fn(&mut IrModel),
) -> ExecutionModel {
    let ir_signals = signals
        .iter()
        .map(|(name, width)| {
            IrSignal::new(
                (*name).to_owned(),
                None,
                IrType::packed(*width, false).unwrap(),
                None,
            )
            .unwrap()
        })
        .collect();
    let processes = assignments
        .into_iter()
        .map(|(name, line, lhs, rhs, reads)| {
            let origin = crate::sim::semantic::Origin::Source {
                path: "siblings.sv".into(),
                line,
                column: 3,
                end_line: line,
                end_column: 40,
                logical: None,
            };
            let mut process = IrProcess::new_with_origin(
                name.clone(),
                format!("top.{name}"),
                IrShape::SensLoop {
                    reads: reads
                        .iter()
                        .map(|&signal| IrDependency::scalar(signals[signal].0))
                        .collect(),
                },
                Vec::new(),
                vec![IrStmt::Assign {
                    lhs,
                    rhs,
                    nba: false,
                }],
                origin,
            )
            .into_continuous_assignment();
            process.set_instance(Some(1));
            process
        })
        .collect::<Vec<IrProcess>>();
    let spawns = processes
        .iter()
        .map(|process| process.c_name().to_owned())
        .collect();
    let mut ir = IrModel::from_parts(
        "top".into(),
        1,
        IrModelParts {
            signals: ir_signals,
            processes,
            spawns,
            ..IrModelParts::default()
        },
    )
    .unwrap();
    ir.vpi_catalog = false;
    observed(&mut ir);
    ExecutionModel::lower(ir).unwrap()
}

/// The 32-bit constant `value`, a select index.
fn index_const(value: u64) -> IrExpr {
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

fn read_of(signal: usize, width: u32) -> IrExpr {
    IrExpr::new(IrExprKind::SigRead(signal), width, false, None)
}

/// `signal[left:right]` of a signal `width` bits wide.
fn part_of(signal: usize, width: u32, left: i64, right: i64) -> IrExpr {
    IrExpr::new(
        IrExprKind::PartSel {
            base: Box::new(read_of(signal, width)),
            left,
            right,
        },
        u32::try_from(left - right + 1).unwrap(),
        false,
        None,
    )
}

fn binary(op: IrBinOp, a: IrExpr, b: IrExpr) -> IrExpr {
    let width = a.width.max(b.width);
    IrExpr::new(
        IrExprKind::Bin {
            op,
            a: Box::new(a),
            b: Box::new(b),
        },
        width,
        false,
        None,
    )
}

fn concat(parts: Vec<IrExpr>) -> IrExpr {
    let width = parts.iter().map(|part| part.width).sum();
    IrExpr::new(IrExprKind::Concat { parts }, width, false, None)
}

const SA: usize = 0;
const SB: usize = 1;
const SW: usize = 2;

/// `w[2i+1:2i] = a[2i+1:2i] ^ b[2i+1:2i]` for i in 0..4.
fn lane_iterations(line: u32) -> Vec<(String, u32, IrLhs, IrExpr, Vec<usize>)> {
    (0..4i64)
        .map(|i| {
            (
                format!("pw{i}"),
                line,
                IrLhs::Part(SW, 2 * i + 1, 2 * i, false),
                binary(
                    IrBinOp::BitXor,
                    part_of(SA, 8, 2 * i + 1, 2 * i),
                    part_of(SB, 8, 2 * i + 1, 2 * i),
                ),
                vec![SA, SB],
            )
        })
        .collect()
}

#[test]
fn iterations_of_one_statement_form_one_group_storing_once() {
    let model = sibling_model(&[("a", 8), ("b", 8), ("w", 8)], lane_iterations(10), |_| {});
    let fusion = fusion(&model);
    assert_eq!(fusion.root_of(0), None);
    for process in 1..4 {
        assert_eq!(fusion.root_of(process), Some(0), "w{process}");
    }
    // The four parts of w, contiguous, become one store of their concatenation, the highest
    // part first.
    let values = (0..4i64)
        .rev()
        .map(|i| {
            binary(
                IrBinOp::BitXor,
                part_of(SA, 8, 2 * i + 1, 2 * i),
                part_of(SB, 8, 2 * i + 1, 2 * i),
            )
        })
        .collect();
    assert_eq!(
        fusion.fused_body(0),
        Some(
            &[IrStmt::Assign {
                lhs: IrLhs::Part(SW, 7, 0, false),
                rhs: concat(values),
                nba: false,
            }][..]
        )
    );
}

#[test]
fn iterations_reading_storage_of_their_own_stay_apart() {
    // w[i] = s_i: every iteration reads another storage, so each wakes alone.
    let assignments = (0..4usize)
        .map(|i| {
            (
                format!("pw{i}"),
                10,
                IrLhs::Part(4, i as i64, i as i64, false),
                IrExpr::new(
                    IrExprKind::BitSel {
                        base: Box::new(read_of(i, 2)),
                        idx: Box::new(index_const(0)),
                    },
                    1,
                    false,
                    None,
                ),
                vec![i],
            )
        })
        .collect();
    let model = sibling_model(
        &[("s0", 2), ("s1", 2), ("s2", 2), ("s3", 2), ("w", 4)],
        assignments,
        |_| {},
    );
    assert_eq!(fusion(&model).absorbed(), 0);
}

#[test]
fn statements_on_other_lines_or_in_a_model_with_observers_stay_apart() {
    let mut assignments = lane_iterations(10);
    assignments[1].1 = 11;
    assignments[3].1 = 12;
    let model = sibling_model(&[("a", 8), ("b", 8), ("w", 8)], assignments, |_| {});
    let fusion_of = fusion(&model);
    // Lines 10 and 11 hold one iteration each besides w0 and w2.
    assert_eq!(fusion_of.root_of(2), Some(0));
    assert_eq!(fusion_of.absorbed(), 1);
    for observed in [
        (|ir: &mut IrModel| ir.vpi_catalog = true) as fn(&mut IrModel),
        |ir: &mut IrModel| ir.waveform = true,
    ] {
        let model = sibling_model(
            &[("a", 8), ("b", 8), ("w", 8)],
            lane_iterations(10),
            observed,
        );
        assert_eq!(fusion(&model).absorbed(), 0);
    }
}

#[test]
fn an_intermediate_read_by_two_sibling_groups_joins_them_as_one() {
    // t_i = a[2i+1:2i]; n[i] = t_i[0] & t_i[1]; l[2i+1:2i] = t_i ^ b[2i+1:2i]: t_i, read by the
    // groups of n and l, merges them and joins.
    const N: usize = 2;
    const L: usize = 3;
    let mut signals = vec![("a", 8), ("b", 8), ("n", 4), ("l", 8)];
    signals.extend([("t0", 2), ("t1", 2), ("t2", 2), ("t3", 2)]);
    let bit = |signal: usize, index: u64| {
        IrExpr::new(
            IrExprKind::BitSel {
                base: Box::new(read_of(signal, 2)),
                idx: Box::new(index_const(index)),
            },
            1,
            false,
            None,
        )
    };
    let mut assignments = Vec::new();
    for i in 0..4usize {
        let t = 4 + i;
        let low = 2 * i as i64;
        assignments.push((
            format!("pt{i}"),
            20,
            IrLhs::Whole(t),
            part_of(SA, 8, low + 1, low),
            vec![SA],
        ));
        assignments.push((
            format!("pn{i}"),
            21,
            IrLhs::Part(N, i as i64, i as i64, false),
            binary(IrBinOp::BitAnd, bit(t, 0), bit(t, 1)),
            vec![t],
        ));
        assignments.push((
            format!("pl{i}"),
            22,
            IrLhs::Part(L, low + 1, low, false),
            binary(IrBinOp::BitXor, read_of(t, 2), part_of(SB, 8, low + 1, low)),
            vec![t, SB],
        ));
    }
    let model = sibling_model(&signals, assignments, |_| {});
    let fusion = fusion(&model);
    // n0, the first member of the highest rank, roots all twelve.
    assert_eq!(fusion.absorbed(), 11);
    for process in (0..12).filter(|&process| process != 1) {
        assert_eq!(fusion.root_of(process), Some(1), "member {process}");
    }
    let body = fusion.fused_body(1).expect("the group's evaluation");
    // t_i, a select of a, stands at each read; n and l are one store each.
    assert_eq!(body.len(), 2, "{body:?}");
    let a_part = |i: i64| part_of(SA, 8, 2 * i + 1, 2 * i);
    let bit_of = |i: i64, index: u64| {
        IrExpr::new(
            IrExprKind::BitSel {
                base: Box::new(a_part(i)),
                idx: Box::new(index_const(index)),
            },
            1,
            false,
            None,
        )
    };
    let n_values = (0..4i64)
        .rev()
        .map(|i| binary(IrBinOp::BitAnd, bit_of(i, 0), bit_of(i, 1)))
        .collect();
    let l_values = (0..4i64)
        .rev()
        .map(|i| binary(IrBinOp::BitXor, a_part(i), part_of(SB, 8, 2 * i + 1, 2 * i)))
        .collect();
    assert!(body.contains(&IrStmt::Assign {
        lhs: IrLhs::Part(N, 3, 0, false),
        rhs: concat(n_values),
        nba: false,
    }));
    assert!(body.contains(&IrStmt::Assign {
        lhs: IrLhs::Part(L, 7, 0, false),
        rhs: concat(l_values),
        nba: false,
    }));
}

#[test]
fn a_long_loop_splits_into_groups_of_the_bound_and_stores_of_one_word() {
    // w[i] = a[i] for i in 0..300: groups of LLG_SIBLING_GROUP_MEMBERS consecutive iterations,
    // each storing its bits in runs of at most LLG_SIBLING_STORE_BITS.
    let count = 300usize;
    let width = count as u32;
    let assignments = (0..count)
        .map(|i| {
            (
                format!("pw{i}"),
                10,
                IrLhs::Part(1, i as i64, i as i64, false),
                part_of(0, width, i as i64, i as i64),
                vec![0],
            )
        })
        .collect();
    let model = sibling_model(&[("a", width), ("w", width)], assignments, |_| {});
    let fusion = fusion(&model);
    let bound = LLG_SIBLING_GROUP_MEMBERS;
    assert_eq!(fusion.absorbed(), count - 2);
    for process in 1..count {
        let root = if process < bound { 0 } else { bound };
        let expected = (process != root).then_some(root);
        assert_eq!(fusion.root_of(process), expected, "w{process}");
    }
    let stores = |root: usize| fusion.fused_body(root).map(<[IrStmt]>::len);
    let word = siblings::LLG_SIBLING_STORE_BITS as usize;
    assert_eq!(stores(0), Some(bound.div_ceil(word)));
    assert_eq!(stores(bound), Some((count - bound).div_ceil(word)));
}
