use super::{FrameId, IrArray, StorageKind, StorageLifetime, StorageOwnership, StorageRef};

#[test]
fn activation_storage_descriptor_keeps_declaration_identity() {
    let storage = StorageRef::for_declaration(
        FrameId::new(7),
        3,
        41,
        StorageLifetime::Automatic,
        StorageOwnership::Owned,
    );

    assert_eq!(storage.frame(), FrameId::new(7));
    assert_eq!(storage.slot(), 3);
    assert_eq!(storage.declaration(), Some(41));
    assert_eq!(storage.lifetime(), StorageLifetime::Automatic);
    assert_eq!(storage.ownership(), StorageOwnership::Owned);
    assert_eq!(storage.kind(), StorageKind::Packed);
    assert_eq!(
        storage.with_kind(StorageKind::Real).kind(),
        StorageKind::Real
    );
    assert_ne!(
        storage,
        StorageRef::new(
            FrameId::new(7),
            3,
            StorageLifetime::Automatic,
            StorageOwnership::Owned,
        )
    );
}

#[test]
fn waveform_array_names_follow_declared_index_orientation() {
    let array = IrArray::new(
        "G_tb_mem".to_owned(),
        "tb\u{1f}mem".to_owned(),
        8,
        false,
        vec![(3, 2), (1, 3)],
    )
    .expect("valid two-dimensional array");

    assert_eq!(
        array.waveform_element_name(0).as_deref(),
        Some("tb\u{1f}mem[3][1]")
    );
    assert_eq!(
        array.waveform_element_name(1).as_deref(),
        Some("tb\u{1f}mem[3][2]")
    );
    assert_eq!(
        array.waveform_element_name(2).as_deref(),
        Some("tb\u{1f}mem[3][3]")
    );
    assert_eq!(
        array.waveform_element_name(3).as_deref(),
        Some("tb\u{1f}mem[2][1]")
    );
    assert_eq!(
        array.waveform_element_name(5).as_deref(),
        Some("tb\u{1f}mem[2][3]")
    );
    assert_eq!(array.waveform_element_name(6), None);
}

#[test]
fn fixed_array_constructor_checks_the_selected_cell_limit() {
    // Two dimensions of 2^22 cells reach the 2^44-cell limit.
    let side = 1i32 << 22;
    assert_eq!(1u64 << 44, super::LLG_MAX_FIXED_ARRAY_CELLS);
    assert!(IrArray::new(
        "at_limit".to_owned(),
        "at_limit".to_owned(),
        1,
        false,
        vec![(0, side - 1), (0, side - 1)],
    )
    .is_ok());
    let error = IrArray::new(
        "above_limit".to_owned(),
        "above_limit".to_owned(),
        1,
        false,
        vec![(0, side), (0, side - 1)],
    )
    .expect_err("fixed-array storage above the selected limit must fail");
    assert_eq!(error.path(), "array.dims");
    assert!(error.detail().contains("selected cell-wise storage limit"));

    let overflow = IrArray::new(
        "overflow".to_owned(),
        "overflow".to_owned(),
        1,
        false,
        vec![(i32::MIN, i32::MAX); 2],
    )
    .expect_err("fixed-array dimension products must use checked arithmetic");
    assert_eq!(overflow.path(), "array.dims[1]");
    assert!(overflow
        .detail()
        .contains("dimension product overflows u64"));
}

#[test]
fn spawn_labels_come_from_the_first_process_with_each_name() {
    use super::{IrModel, IrProcess, IrShape};
    let mut model = IrModel::new("spawns".to_owned(), 1).unwrap();
    for (name, label) in [("p_a", "first a"), ("p_b", "only b"), ("p_a", "second a")] {
        model.processes.push(IrProcess::new(
            name.to_owned(),
            label.to_owned(),
            IrShape::RunOnce,
            Vec::new(),
            Vec::new(),
        ));
    }
    model.spawns = ["p_b", "p_a", "p_missing", "p_a"]
        .map(str::to_owned)
        .to_vec();
    assert_eq!(
        model.spawn_list(),
        vec![
            ("p_b", "only b"),
            ("p_a", "first a"),
            ("p_missing", ""),
            ("p_a", "first a"),
        ]
    );
}

#[test]
fn module_path_sets_check_sources_destinations_and_ranges() {
    use super::{
        IrModel, IrModulePath, IrModulePathDestination, IrModulePathSet, IrNetGroup, IrNetKind,
        IrPathPolarity, IrProcess, IrShape, IrSignal, IrStmt, IrType,
    };
    let packed = |name: &str, width: u32| {
        IrSignal::new(
            name.to_owned(),
            None,
            IrType::Packed {
                width,
                signed: false,
                two_state: false,
            },
            None,
        )
        .unwrap()
    };
    let path = |source_lsb, source_width, dest_lsb, dest_width, full| {
        IrModulePath::new(
            0,
            source_lsb,
            source_width,
            dest_lsb,
            dest_width,
            full,
            IrPathPolarity::Unknown,
            [1; 12],
            "f.v:1:1".to_owned(),
        )
    };
    let model_with = |paths: Vec<IrModulePath>, group: usize| {
        let mut model = IrModel::new("paths".to_owned(), 1).unwrap();
        model.signals.push(packed("a", 4));
        let mut y = packed("y", 4);
        y.net_driver = Some((0, 0));
        y.c_name = "g_net_0.resolved".to_owned();
        model.signals.push(y);
        model
            .net_groups
            .push(IrNetGroup::new("g_net_0".to_owned(), 4, false, IrNetKind::Wire, 1).unwrap());
        model.module_paths.push(IrModulePathSet::new(
            "tb.u".to_owned(),
            vec![0],
            vec![IrModulePathDestination::new(group, paths)],
        ));
        model.processes.push(IrProcess::new(
            "p_stamp".to_owned(),
            "tb.u.specify".to_owned(),
            IrShape::RunOnce,
            Vec::new(),
            vec![IrStmt::ModulePathStamp { set: 0 }],
        ));
        model
    };
    model_with(vec![path(0, 4, 0, 4, false), path(1, 2, 3, 1, true)], 0)
        .validate()
        .expect("well-formed module paths");
    for (paths, group, detail) in [
        (vec![path(0, 4, 0, 4, false)], 1, "names no net group"),
        (Vec::new(), 0, "has no path"),
        (vec![path(2, 3, 0, 3, false)], 0, "outside its storage"),
        (vec![path(0, 1, 3, 2, true)], 0, "outside its storage"),
        (vec![path(0, 2, 0, 1, false)], 0, "differ in width"),
    ] {
        let error = model_with(paths, group).validate().unwrap_err();
        assert!(error.detail().contains(detail), "{detail}: {error:?}");
    }
    let mut model = model_with(vec![path(0, 4, 0, 4, false)], 0);
    model.processes[0].body = vec![IrStmt::ModulePathStamp { set: 1 }];
    assert!(model
        .validate()
        .unwrap_err()
        .detail()
        .contains("names no module path set"));
    // ADV-008 triggers, limits, styles and options.
    use super::{IrPathCondition, IrPathEdge, IrPathLimits};
    let mut model = model_with(
        vec![
            path(0, 4, 0, 4, false)
                .with_trigger(IrPathEdge::Posedge, IrPathCondition::If(0))
                .with_group(1)
                .with_limits(IrPathLimits::uniform(2, 5)),
            path(0, 4, 0, 4, false)
                .with_trigger(IrPathEdge::None, IrPathCondition::IfNone)
                .with_group(1),
        ],
        0,
    );
    model.module_paths[0] =
        model.module_paths[0]
            .clone()
            .with_conditions(vec![super::IrExpr::try_new(
                super::IrExprKind::SigRead(0),
                4,
                false,
                None,
            )
            .unwrap()]);
    model.module_paths[0].destinations[0].styles = Some(vec![0, 1, 2, 3]);
    model
        .validate()
        .expect("conditions, groups, limits and styles");
    let broken = |edit: &dyn Fn(&mut IrModel), detail: &str| {
        let mut broken = model.clone();
        edit(&mut broken);
        let error = broken.validate().unwrap_err();
        assert!(error.detail().contains(detail), "{detail}: {error:?}");
    };
    broken(
        &|model| model.module_paths[0].conditions.clear(),
        "names no condition of its set",
    );
    broken(
        &|model| {
            model.module_paths[0].conditions[0] =
                super::IrExpr::try_new(super::IrExprKind::SigRead(9), 1, false, None).unwrap()
        },
        "signal index 9 is out of bounds",
    );
    broken(
        &|model| model.module_paths[0].destinations[0].paths[1].group = 0,
        "an ifnone module path needs a path group",
    );
    broken(
        &|model| {
            model.module_paths[0].destinations[0].paths[0].limits =
                Some(Box::new(IrPathLimits::uniform(5, 2)))
        },
        "error limit below its reject limit",
    );
    broken(
        &|model| model.module_paths[0].destinations[0].styles = Some(vec![0; 3]),
        "styles must cover the destination bits",
    );
    broken(
        &|model| model.path_pulse.reject_percent = 101,
        "pulse limit percentages",
    );
    broken(
        &|model| {
            model.path_pulse.reject_percent = 60;
            model.path_pulse.error_percent = 40;
        },
        "pulse limit percentages",
    );
}

#[test]
fn timing_check_sets_check_terminals_events_and_notifiers() {
    use super::{
        IrExpr, IrExprKind, IrModel, IrProcess, IrShape, IrSignal, IrStmt, IrTimingCheck,
        IrTimingCheckKind, IrTimingCheckSet, IrTimingCondition, IrTimingEvent, IrTimingLine,
        IrTimingLineStorage, IrTimingTerminal, IrType,
    };
    let packed = |name: &str, width: u32| {
        IrSignal::new(
            name.to_owned(),
            None,
            IrType::Packed {
                width,
                signed: false,
                two_state: false,
            },
            None,
        )
        .unwrap()
    };
    let check = |kind, reference: IrTimingEvent, data: IrTimingEvent, notifier| {
        IrTimingCheck::new(
            kind,
            reference,
            data,
            10,
            0,
            notifier,
            "f.v:1:1".to_owned(),
            "$setup".to_owned(),
        )
    };
    let enabled = Some(IrTimingCondition::new(0, false));
    let model_with = |checks: Vec<IrTimingCheck>, terminal: IrTimingTerminal, notify: usize| {
        let mut model = IrModel::new("checks".to_owned(), 1).unwrap();
        model.signals.push(packed("d", 4));
        model.signals.push(packed("n", 1));
        model.signals.push(packed("doorbell", 1));
        model.timing_checks.push(IrTimingCheckSet::new(
            "tb.u".to_owned(),
            vec![IrTimingTerminal::new(0, 0, 1), terminal],
            checks,
            vec![IrExpr::try_new(IrExprKind::SigRead(0), 4, false, None).unwrap()],
            vec![notify],
        ));
        model.timing_doorbell = Some(2);
        model.processes.push(IrProcess::new(
            "p_check".to_owned(),
            "specify".to_owned(),
            IrShape::RunOnce,
            Vec::new(),
            vec![IrStmt::TimingCheckStep],
        ));
        model
    };
    let setup = check(
        IrTimingCheckKind::Setup,
        IrTimingEvent::new(1, 0x23, enabled),
        IrTimingEvent::new(0, 0, None),
        Some(0),
    );
    let width = check(
        IrTimingCheckKind::Width,
        IrTimingEvent::new(1, 0x23, None),
        IrTimingEvent::new(1, 0x1c, None),
        None,
    );
    model_with(
        vec![setup.clone(), width],
        IrTimingTerminal::new(0, 1, 3),
        1,
    )
    .validate()
    .expect("well-formed timing checks");
    let derived = check(
        IrTimingCheckKind::Period,
        IrTimingEvent::new(1, 0x23, None),
        IrTimingEvent::new(0, 0x23, None),
        None,
    );
    let unedged = check(
        IrTimingCheckKind::NoChange,
        IrTimingEvent::new(1, 0, None),
        IrTimingEvent::new(0, 0, None),
        None,
    );
    let mut stray = setup.clone();
    stray.reference.edges = 0x40;
    let mut unconditioned = setup.clone();
    unconditioned.data.condition = Some(IrTimingCondition::new(3, true));
    let mut unnamed = setup.clone();
    unnamed.notifier = Some(1);
    let mut far = setup.clone();
    far.data.terminal = 2;
    for (checks, terminal, notify, detail) in [
        (
            vec![setup.clone()],
            IrTimingTerminal::new(0, 2, 3),
            1,
            "range of a packed signal",
        ),
        (
            vec![setup.clone()],
            IrTimingTerminal::new(1, 0, 1),
            0,
            "notifier must be a 1-bit",
        ),
        (
            vec![far],
            IrTimingTerminal::new(0, 1, 3),
            1,
            "names no terminal",
        ),
        (
            vec![stray],
            IrTimingTerminal::new(0, 1, 3),
            1,
            "unknown edge bit",
        ),
        (
            vec![unconditioned],
            IrTimingTerminal::new(0, 1, 3),
            1,
            "names no condition",
        ),
        (
            vec![unnamed],
            IrTimingTerminal::new(0, 1, 3),
            1,
            "names no notifier",
        ),
        (
            vec![derived],
            IrTimingTerminal::new(0, 1, 3),
            1,
            "share the reference terminal",
        ),
        (
            vec![unedged],
            IrTimingTerminal::new(0, 1, 3),
            1,
            "needs an edge",
        ),
        (
            Vec::new(),
            IrTimingTerminal::new(0, 1, 3),
            1,
            "has no check",
        ),
    ] {
        let error = model_with(checks, terminal, notify).validate().unwrap_err();
        assert!(error.detail().contains(detail), "{detail}: {error:?}");
    }
    let mut model = model_with(vec![setup.clone()], IrTimingTerminal::new(0, 1, 3), 1);
    model.timing_doorbell = None;
    assert!(model.validate().unwrap_err().detail().contains("doorbell"));
    let mut model = model_with(vec![setup.clone()], IrTimingTerminal::new(0, 1, 3), 1);
    model.timing_doorbell = Some(0);
    assert!(model.validate().unwrap_err().detail().contains("1-bit"));
    let mut model = model_with(vec![setup.clone()], IrTimingTerminal::new(0, 1, 3), 1);
    model.timing_checks.clear();
    model.timing_doorbell = None;
    assert!(model
        .validate()
        .unwrap_err()
        .detail()
        .contains("without timing checks"));
    // Delayed signals: a line copies a terminal into a terminal of the same
    // width that names it as its line.
    let lined = |target: IrTimingTerminal, storage| {
        let mut model = model_with(vec![setup.clone()], IrTimingTerminal::new(0, 1, 3), 1);
        model.timing_checks[0].terminals.push(target);
        model.timing_checks[0].lines = vec![IrTimingLine::new(0, 2, storage, 3, 4)];
        model
    };
    let mut owned = IrTimingTerminal::new(0, 3, 1);
    owned.line = Some(0);
    lined(owned, IrTimingLineStorage::Variable)
        .validate()
        .expect("well-formed delayed signal");
    for (target, storage, detail) in [
        (
            IrTimingTerminal::new(0, 3, 1),
            IrTimingLineStorage::Variable,
            "own its target",
        ),
        (
            {
                let mut wide = IrTimingTerminal::new(0, 2, 2);
                wide.line = Some(0);
                wide
            },
            IrTimingLineStorage::Variable,
            "own its target",
        ),
        (
            owned,
            IrTimingLineStorage::Net { group: 0, slot: 0 },
            "net driver slot",
        ),
    ] {
        let error = lined(target, storage).validate().unwrap_err();
        assert!(error.detail().contains(detail), "{detail}: {error:?}");
    }
}

#[test]
fn net_view_part_accepts_only_one_ordered_run_over_the_whole_width() {
    use super::{IrNetAliasBinding, IrSignal, IrType};
    let view = |width: u32, bindings: &[(usize, usize, u32, u32)]| {
        let mut signal = IrSignal::new(
            "G_view".to_owned(),
            None,
            IrType::Packed {
                width,
                signed: false,
                two_state: false,
            },
            None,
        )
        .unwrap();
        for &(group, slot, signal_bit, group_bit) in bindings {
            signal.net_alias.push(IrNetAliasBinding {
                group,
                slot,
                signal_bit,
                group_bit,
            });
        }
        signal.net_view_part()
    };
    assert_eq!(view(4, &[]), None);
    // Any binding order; the run starts at the group bit of signal bit 0.
    assert_eq!(
        view(3, &[(2, 1, 2, 7), (2, 1, 0, 5), (2, 1, 1, 6)]),
        Some((2, 1, 5))
    );
    assert_eq!(view(1, &[(0, 3, 0, 0)]), Some((0, 3, 0)));
    // A reversed run, a second slot or group, a gap, a duplicate and an
    // uncovered bit each keep the general view.
    assert_eq!(view(2, &[(0, 0, 0, 1), (0, 0, 1, 0)]), None);
    assert_eq!(view(2, &[(0, 0, 0, 0), (0, 1, 1, 1)]), None);
    assert_eq!(view(2, &[(0, 0, 0, 0), (1, 0, 1, 1)]), None);
    assert_eq!(view(2, &[(0, 0, 0, 0), (0, 0, 1, 2)]), None);
    assert_eq!(view(2, &[(0, 0, 0, 0), (0, 0, 0, 0)]), None);
    assert_eq!(view(2, &[(0, 0, 0, 0)]), None);
    assert_eq!(view(1, &[(0, 0, 1, 1)]), None);
    // Signal bit 1 of a run starting below group bit 0 cannot exist.
    assert_eq!(view(2, &[(0, 0, 1, 0), (0, 0, 0, 1)]), None);
}

/// Which assertions are registered is decided in one pass: the assumes of
/// the free checker variable sets are read once, not once per assertion,
/// and an always-true assume stays registered only when a set names it.
#[test]
fn registered_assertions_read_each_free_set_assume_once() {
    use super::{
        IrAssertion, IrConcurrentAssertionKind, IrConst, IrExpr, IrExprKind, IrFreeSet, IrModel,
    };
    let holds = || {
        IrExpr::new(
            IrExprKind::Const(IrConst::packed(vec![1], vec![0], vec![], 1, false, None).unwrap()),
            1,
            false,
            None,
        )
    };
    for count in [64u64, 256] {
        let mut model = IrModel::new("free_sets".to_owned(), 1).unwrap();
        for identity in 0..count {
            model.assertions.push(IrAssertion::new(
                identity,
                "tb".to_owned(),
                format!("a{identity}"),
                "tb:1".to_owned(),
                IrConcurrentAssertionKind::Assume,
                0,
                true,
                None,
                None,
                holds(),
                true,
                None,
                None,
            ));
            if identity % 2 == 0 {
                model.free_sets.push(IrFreeSet::new(
                    format!("tb.c{identity}"),
                    format!("solve_{identity}"),
                    vec![identity],
                ));
            }
        }
        let mut evaluated = Vec::new();
        let reads = crate::work::counted(crate::work::Work::FreeSetAssumes, || {
            evaluated = model.evaluated_assertions();
        });
        assert_eq!(reads as u64, count / 2);
        assert!(evaluated
            .iter()
            .enumerate()
            .all(|(identity, registered)| *registered == (identity % 2 == 0)));
    }
}
