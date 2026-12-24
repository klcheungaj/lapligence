use super::*;
use crate::sim::emit_c::model::render_with_sharing_threshold;

fn render(model: IrModel) -> String {
    let execution = ExecutionModel::lower(model).unwrap();
    render_with_sharing_threshold(&execution, usize::MAX).unwrap()
}

fn lifecycle(source: &str, name: &str) -> String {
    source
        .split_once(&format!("static void {name}(void) {{\n"))
        .unwrap()
        .1
        .split_once("\n}\n")
        .unwrap()
        .0
        .to_owned()
}

fn net_model(nets: usize, drivers: usize) -> IrModel {
    let mut model = IrModel::new("net_storage".to_owned(), 1).unwrap();
    for index in 0..nets {
        model.net_groups.push(
            IrNetGroup::new(format!("g_net_{index}"), 65, true, IrNetKind::Wire, drivers).unwrap(),
        );
    }
    model
}

#[test]
fn driver_cells_use_one_array_and_constant_lifecycle_bodies() {
    let small = render(net_model(1, 1));
    let large = render(net_model(1, 10000));
    // Cells, driver pointers, index nodes and scratch come from exact-size
    // pools that `llg_net_layout` slices at start.
    for pool in [
        "static sv4_t llg_net_cell_pool[10000];",
        "static sv4_t* llg_net_driver_pool[10000];",
        "static llg_net_driver_index_t llg_net_index_pool[10000];",
        "static int32_t llg_net_overlap_pool[10000];",
    ] {
        assert!(large.contains(pool), "{pool}");
    }
    assert!(large.contains("static llg_net_t g_net_0;"));
    // Equal strength0 and strength1 vectors share one interned table.
    assert!(large.contains(", 10000, llg_net_strength_0, llg_net_strength_0, "));
    assert!(!large.contains("g_net_0__cells"));
    assert!(!large.contains("g_net_0_d0"));
    for name in ["llg_model_storage_defaults", "llg_model_storage_destroy"] {
        let body = lifecycle(&large, name);
        assert_eq!(body, lifecycle(&small, name));
        assert!(body.contains("for (int32_t slot = 0; slot < net->n_drivers; ++slot)"));
        assert!(!body.contains("__cells["));
    }
    assert!(large.contains("sv4_destroy(net->drivers[slot]);"));
}

#[test]
fn heterogeneous_nets_use_descriptor_rows() {
    let mut model = net_model(0, 0);
    for (index, kind) in [
        IrNetKind::Wire,
        IrNetKind::Wand,
        IrNetKind::Wor,
        IrNetKind::Tri0,
        IrNetKind::Tri1,
        IrNetKind::Supply0,
        IrNetKind::Supply1,
    ]
    .into_iter()
    .enumerate()
    {
        model.net_groups.push(
            IrNetGroup::new(
                format!("g_net_{index}"),
                (index * 32 + 1) as u32,
                index % 2 == 1,
                kind,
                index + 1,
            )
            .unwrap(),
        );
    }
    let source = render(model);
    let kinds = [
        IrNetKind::Wire,
        IrNetKind::Wand,
        IrNetKind::Wor,
        IrNetKind::Tri0,
        IrNetKind::Tri1,
        IrNetKind::Supply0,
        IrNetKind::Supply1,
    ];
    for (index, fill) in [3, 3, 3, 0, 1, 0, 1].into_iter().enumerate() {
        // Every net has its own shape row: width, signedness, resolution,
        // propagation, net delay, start fill, path destination, drivers.
        assert!(source.contains(&format!(
            "    {{ {}u, {}, {}, 0, 0, {fill}, 0, {}, ",
            index * 32 + 1,
            index % 2,
            kinds[index].c_value(),
            index + 1
        )));
        assert!(source.contains(&format!("    {{ &g_net_{index}, {index}u }},\n")));
    }
    let small = render(net_model(1, 2));
    let large = render(net_model(1024, 2));
    // Equal nets share one shape and cost one row each.
    assert!(large.contains("static const llg_net_shape_t llg_net_shapes[1] = {"));
    assert_eq!(large.matches("    { &g_net_").count(), 1024);
    for name in ["llg_model_storage_defaults", "llg_model_storage_destroy"] {
        assert_eq!(lifecycle(&small, name), lifecycle(&large, name));
    }
}

fn array_model(width: u32) -> IrModel {
    let mut model = net_model(0, 0);
    for (array_index, elements) in [vec![0, 2], vec![], vec![1]].into_iter().enumerate() {
        let mut array = IrArray::new(
            format!("G_array_{array_index}"),
            String::new(),
            width,
            false,
            vec![(2, 0)],
        )
        .unwrap();
        for element in elements {
            let signal_index = model.signals.len();
            let mut signal = IrSignal::new(
                format!("G_element_{array_index}_{element}"),
                None,
                IrType::Packed {
                    width,
                    signed: false,
                    two_state: false,
                },
                None,
            )
            .unwrap();
            for bit in 0..width {
                let group = model.net_groups.len();
                model.net_groups.push(
                    IrNetGroup::new(format!("g_bit_{group}"), 1, false, IrNetKind::Wire, 2)
                        .unwrap(),
                );
                signal.net_alias.push(IrNetAliasBinding {
                    group,
                    slot: 0,
                    signal_bit: bit,
                    group_bit: 0,
                });
            }
            model.signals.push(signal);
            array.net_elements.push((element, signal_index));
        }
        model.arrays.push(array);
        model.init_steps.push(IrInitStep::FillArrayZ(array_index));
    }
    model
}

#[test]
fn bit_net_arrays_use_rows_and_refresh_only_their_own_aliases() {
    let small = render(array_model(7));
    let large = render(array_model(65));
    // One row per published cell, in array and cell order, naming its run
    // of parts (one per bit-wide group here).
    assert!(large.contains(
        "    { &G_array_0[0], 0u, 65u, 65u, 0 },\n    { &G_array_0[2], 65u, 65u, 65u, 0 },\n    { &G_array_2[1], 130u, 65u, 65u, 0 },\n"
    ));
    assert!(large.contains("static llg_net_alias_t llg_array_nets[3];"));
    assert!(large.contains("static const llg_net_alias_part_t llg_array_net_parts[195] = {"));
    assert!(large.contains("for (size_t _llg_n = 0; _llg_n < 2; ++_llg_n)"));
    assert!(large.contains("for (size_t _llg_n = 2; _llg_n < 3; ++_llg_n)"));
    assert_eq!(
        large
            .matches("sv4_replace(alias->storage, llg_net_alias_read(alias));")
            .count(),
        2
    );
    for name in ["llg_model_storage_defaults", "llg_model_storage_destroy"] {
        let body = lifecycle(&large, name);
        assert_eq!(
            body.lines().count(),
            lifecycle(&small, name).lines().count()
        );
        assert!(!body.contains("g_bit_"));
        assert!(!body.contains("G_array_0[2]") && !body.contains("llg_array_nets[1]"));
    }
}

#[test]
fn net_storage_restarts_with_empty_cells_indexes_and_alias_lists() {
    let mut model = array_model(7);
    model
        .net_groups
        .push(IrNetGroup::new("g_pull".to_owned(), 129, true, IrNetKind::Tri1, 1).unwrap());
    let mut source = render(model).replacen(
        "#define LLG_MODEL_VALUE_ABI 5",
        "#define LLG_MODEL_VALUE_ABI 5\n#define LLG_MODEL_NO_MAIN 1",
        1,
    );
    source.push_str(
        r#"
int main(void) {
    for (int cycle = 0; cycle < 8; ++cycle) {
        if (llg_model_start(0, NULL)) return 1;
        if (llg_sv4_width(g_pull.resolved) != 129 || !llg_sv4_signed(g_pull.resolved) ||
            llg_sv4_word(g_pull.resolved, 0, LLG_SV4_BITS) != UINT64_MAX ||
            llg_sv4_word(g_pull.resolved, 1, LLG_SV4_BITS) != UINT64_MAX || llg_sv4_word(g_pull.resolved, 2, LLG_SV4_BITS) != 1) return 2;
        if (g_bit_0.n_aliases != 2 || g_bit_0.index_root != -1 ||
            g_bit_0.driver_index[0].active || g_bit_0.driver_index[1].active) return 3;
        if (g_bit_0.drivers[1] != g_bit_0.drivers[0] + 1 ||
            llg_sv4_word(*g_bit_0.drivers[0], 0, LLG_SV4_Z) != 1 || llg_sv4_word(*g_bit_0.drivers[1], 0, LLG_SV4_Z) != 1) return 4;
        sv4_t one = sv4_from_u64(1, 1, 0);
        llg_net_write(&g_bit_0, 1, one);
        sv4_destroy(&one);
        if (llg_sv4_word(g_bit_0.resolved, 0, LLG_SV4_BITS) != 1 || !g_bit_0.driver_index[1].active ||
            llg_sv4_word(G_array_0[0], 0, LLG_SV4_BITS) != 1 || llg_sv4_word(llg_array_nets[0].visible, 0, LLG_SV4_BITS) != 1) return 5;
        if (llg_model_close()) return 6;
        if (llg_sv4_width(*g_bit_0.drivers[0]) || llg_sv4_width(*g_bit_0.drivers[1]) ||
            llg_sv4_width(g_bit_0.resolved) || llg_sv4_width(g_pull.resolved) ||
            g_bit_0.aliases || g_bit_0.n_aliases || g_bit_0.alias_capacity ||
            llg_sv4_width(llg_array_nets[0].visible)) return 7;
    }
    return 0;
}
"#,
    );
    let directory = toolchain::Directory::new("net-storage-restart");
    let binary =
        crate::sim::build::build_model_cmake(directory.path(), &[("model.c", &source)]).unwrap();
    let result = toolchain::execute(&binary);
    assert!(result.status.success(), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    assert!(result.stderr.is_empty(), "{result:?}");
}

fn contribution_model(count: usize, delayed: bool) -> IrModel {
    let mut model = IrModel::new("net_contributions".to_owned(), 129).unwrap();
    let mut body = vec![IrStmt::DeclLocal {
        name: "captured".to_owned(),
        width: 129,
        signed: false,
        two_state: false,
        init: Some(Box::new(number(1, 129))),
    }];
    for index in 0..count {
        let group = model.net_groups.len();
        let width = if index % 2 == 0 { 1 } else { 65 };
        model.net_groups.push(
            IrNetGroup::new(format!("g_part_{index}"), width, false, IrNetKind::Wire, 1).unwrap(),
        );
        let mut signal = IrSignal::new(
            format!("g_part_{index}.resolved"),
            None,
            IrType::Packed {
                width,
                signed: false,
                two_state: false,
            },
            None,
        )
        .unwrap();
        signal.net_driver = Some((group, 0));
        let target = model.signals.len();
        model.signals.push(signal);
        let rhs = IrExpr::new(
            IrExprKind::PartSel {
                base: Box::new(IrExpr::new(
                    IrExprKind::LocalRead("captured".to_owned()),
                    129,
                    false,
                    None,
                )),
                left: i64::from(width - 1),
                right: 0,
            },
            width,
            false,
            None,
        );
        body.push(if delayed {
            IrStmt::InertialAssign {
                lhs: IrLhs::Whole(target),
                rhs,
                delay: crate::sim::ir::IrInertialDelay::Constant(IrTransitionDelay {
                    rise: 2,
                    fall: 3,
                    turn_off: 4,
                }),
            }
        } else {
            IrStmt::Assign {
                lhs: IrLhs::Whole(target),
                rhs,
                nba: false,
            }
        });
    }
    model.processes.push(IrProcess::new(
        "p_contribute".to_owned(),
        "tb.assign".to_owned(),
        IrShape::RunOnce,
        Vec::new(),
        body,
    ));
    model.spawns.push("p_contribute".to_owned());
    model
}

#[test]
fn many_electrical_contributions_have_constant_executable_work_shape() {
    for count in [4, 41, 100] {
        let source = render(contribution_model(count, false));
        assert!(source.contains("uint32_t cast_width; uint8_t cast_signed;"));
        assert_eq!(source.matches("].cast_width").count(), 1);
        assert_eq!(source.matches("].cast_signed").count(), 1);
        assert_eq!(
            source
                .matches("static const llg_net_drive_row_t llg_net_rows_")
                .count(),
            1
        );
        assert_eq!(source.matches("llg_net_write(").count(), 1);
        assert_eq!(source.matches("sv4_part_select_to(").count(), 1);
        assert_eq!(source.matches("for (; _llg_net_i_").count(), 1);
        for index in 0..count {
            let width = if index % 2 == 0 { 1 } else { 65 };
            assert!(source.contains(&format!(
                "{{ &g_part_{index}, 0, {}LL, 0LL, {width}, 0 }}",
                width - 1
            )));
        }
    }
}

#[test]
fn delayed_electrical_contributions_keep_one_inertial_handle_per_row() {
    let source = render(contribution_model(41, true));
    assert!(source.contains("uint32_t cast_width; uint8_t cast_signed;"));
    assert_eq!(source.matches("].cast_width").count(), 1);
    assert_eq!(source.matches("].cast_signed").count(), 1);
    assert_eq!(source.matches("llg_inertial_net(").count(), 1);
    assert!(source.contains("[41] = {0};"));
    assert!(source.contains("2ULL, 3ULL, 4ULL"));
    assert_eq!(source.matches("for (; _llg_net_i_").count(), 1);
}

#[test]
fn electrical_batch_casts_remain_explicit_for_heterogeneous_row_shapes() {
    for delayed in [false, true] {
        let mut model = contribution_model(4, delayed);
        for index in [1, 2] {
            model.net_groups[index].signed = true;
            model.signals[index].ty = IrType::Packed {
                width: model.net_groups[index].width,
                signed: true,
                two_state: false,
            };
        }
        let rhs = match model.processes[0].body.last_mut().unwrap() {
            IrStmt::Assign { rhs, .. } | IrStmt::InertialAssign { rhs, .. } => rhs,
            _ => unreachable!(),
        };
        if let IrExprKind::PartSel { left, .. } = &mut rhs.kind {
            *left = 63;
            rhs.width = 64;
        }
        let source = render(model);
        assert_eq!(source.matches("sv4_cast_to(").count(), 1);
        assert_eq!(source.matches("].cast_width").count(), 1);
        assert_eq!(source.matches("].cast_signed").count(), 1);
        assert!(source.contains("{ &g_part_0, 0, 0LL, 0LL, 1, 0 }"));
        assert!(source.contains("{ &g_part_1, 0, 64LL, 0LL, 65, 1 }"));
        assert!(source.contains("{ &g_part_2, 0, 0LL, 0LL, 1, 1 }"));
        assert!(source.contains("{ &g_part_3, 0, 63LL, 0LL, 65, 0 }"));
        assert_eq!(source.matches("sv4_part_select_to(").count(), 1);
    }
}

#[test]
fn declared_view_bindings_render_contiguous_runs() {
    let mut model = net_model(2, 2);
    let mut array =
        IrArray::new("G_view".to_owned(), String::new(), 16, false, vec![(0, 0)]).unwrap();
    let mut signal = IrSignal::new(
        "G_view_element".to_owned(),
        None,
        IrType::Packed {
            width: 16,
            signed: false,
            two_state: false,
        },
        None,
    )
    .unwrap();
    // Bits 0..10 map onto group 0 from bit 3, bits 10..12 onto group 1 slot 1
    // and bits 12..16 back onto group 0 with a gap; insertion order is
    // shuffled so runs come from the binding coordinates, not their order.
    let mut bindings = (0..10)
        .map(|bit| (0, 0, bit, bit + 3))
        .chain((10..12).map(|bit| (1, 1, bit, bit - 10)))
        .chain((12..16).map(|bit| (0, 0, bit, bit + 8)))
        .collect::<Vec<_>>();
    bindings.reverse();
    for (group, slot, signal_bit, group_bit) in bindings {
        signal.net_alias.push(IrNetAliasBinding {
            group,
            slot,
            signal_bit,
            group_bit,
        });
    }
    let signal_index = model.signals.len();
    model.signals.push(signal);
    array.net_elements.push((0, signal_index));
    model.arrays.push(array);
    model.init_steps.push(IrInitStep::FillArrayZ(0));
    let source = render(model);
    assert!(source.contains(
        "llg_array_net_parts[3] = {\n    { &g_net_0, 0, 0, 3, 10 },\n    { &g_net_0, 0, 12, 20, 4 },\n    { &g_net_1, 1, 10, 0, 2 },\n};"
    ));
    assert!(source.contains("    { &G_view[0], 0u, 3u, 16u, 0 },\n"));
}

#[test]
fn module_path_tables_bind_only_their_destination_nets() {
    use crate::sim::ir::{IrModulePath, IrModulePathDestination, IrModulePathSet, IrPathPolarity};
    let plain = render(net_model(2, 1));
    assert!(!plain.contains("llg_path_set"));
    assert!(!plain.contains("llg_module_paths_start"));

    let mut model = net_model(2, 1);
    model.signals.push(
        IrSignal::new(
            "G_tb_a".to_owned(),
            Some("tb.a".to_owned()),
            IrType::Packed {
                width: 2,
                signed: false,
                two_state: false,
            },
            None,
        )
        .unwrap(),
    );
    let mut delays = [0u64; 12];
    for (index, delay) in delays.iter_mut().enumerate() {
        *delay = index as u64 + 1;
    }
    model.module_paths.push(IrModulePathSet::new(
        "tb.u".to_owned(),
        vec![0],
        vec![IrModulePathDestination::new(
            1,
            vec![IrModulePath::new(
                0,
                1,
                1,
                3,
                2,
                true,
                IrPathPolarity::Negative,
                delays,
                "f.v:7:5".to_owned(),
            )],
        )],
    ));
    let source = render(model);
    // Only the destination net gets a path-stage record per bit.
    assert!(source.contains("static llg_inertial_t* llg_net_path_bit_pool[65];"));
    assert!(source.contains("    { &g_net_0, 0u },\n    { &g_net_1, 1u },\n"));
    let shapes = source
        .split_once("llg_net_shapes[2] = {\n")
        .unwrap()
        .1
        .split_once("};")
        .unwrap()
        .0;
    let shapes = shapes.lines().collect::<Vec<_>>();
    assert!(
        shapes[0].contains("LLG_RESOLVE_WIRE, 0, 0, 3, 0, 1, "),
        "{shapes:?}"
    );
    assert!(
        shapes[1].contains("LLG_RESOLVE_WIRE, 1, 0, 3, 1, 1, "),
        "{shapes:?}"
    );
    assert!(source.contains("static llg_module_path_set_t llg_path_set_0;"));
    assert!(source.contains("static llg_module_path_t llg_path_row_pool[1];"));
    assert!(source.contains("static sv4_t* const llg_path_source_refs[] = {\n    &G_tb_a,\n};"));
    assert!(source.contains("static llg_net_t* const llg_path_dest_nets[] = {\n    &g_net_1,\n};"));
    assert!(source.contains(
        "static const llg_module_path_t llg_path_template_0_rows[] = { { 0, 1, 1, 3, 2, 1, 2, \
         { 1ULL, 2ULL, 3ULL, 4ULL, 5ULL, 6ULL, 7ULL, 8ULL, 9ULL, 10ULL, 11ULL, 12ULL }, \
         \"f.v:7:5\", .edge = 0 } };"
    ));
    assert!(source.contains(
        "    { 1u, 1u, llg_path_template_0_dest_paths, NULL, llg_path_template_0_rows, NULL, NULL, 0u },"
    ));
    assert!(source.contains("    { &llg_path_set_0, \"tb.u\", 0u, NULL },"));
    let defaults = lifecycle(&source, "llg_model_storage_defaults");
    let layout = defaults.find("llg_module_paths_layout(").unwrap();
    let start = defaults
        .find("llg_module_paths_start(llg_path_sets[_llg_n].set);")
        .unwrap();
    assert!(layout < start);
}

#[test]
fn module_path_triggers_limits_styles_and_options_are_emitted() {
    use crate::sim::ir::{
        IrExpr, IrExprKind, IrModulePath, IrModulePathDestination, IrModulePathSet,
        IrPathCondition, IrPathEdge, IrPathLimits, IrPathPolarity, IrPathPulseOptions,
        IrPulseStyle,
    };
    let mut model = net_model(2, 1);
    model.signals.push(
        IrSignal::new(
            "G_tb_a".to_owned(),
            Some("tb.a".to_owned()),
            IrType::Packed {
                width: 1,
                signed: false,
                two_state: false,
            },
            None,
        )
        .unwrap(),
    );
    let path = || {
        IrModulePath::new(
            0,
            0,
            1,
            0,
            1,
            true,
            IrPathPolarity::Unknown,
            [4; 12],
            "f.v:3:5".to_owned(),
        )
    };
    let mut destination = IrModulePathDestination::new(
        1,
        vec![
            path()
                .with_trigger(IrPathEdge::Negedge, IrPathCondition::If(0))
                .with_group(1)
                .with_limits(IrPathLimits::uniform(1, 3)),
            path()
                .with_trigger(IrPathEdge::None, IrPathCondition::IfNone)
                .with_group(1),
        ],
    );
    destination.styles = Some(vec![3; 65]);
    let condition = IrExpr::try_new(IrExprKind::SigRead(0), 1, false, None).unwrap();
    model.module_paths.push(
        IrModulePathSet::new("tb.u".to_owned(), vec![0], vec![destination])
            .with_conditions(vec![condition]),
    );
    model.path_pulse = IrPathPulseOptions {
        reject_percent: 40,
        error_percent: 80,
        style: Some(IrPulseStyle::OnDetect),
        show_cancelled: Some(false),
    };
    let source = render(model);
    // Limits and styles are template tables; the runtime copies the limits
    // into the writable pool, which back-annotation may rewrite.
    assert!(source.contains("static const uint64_t llg_path_limits_1[] = { 1ULL, 1ULL,"));
    assert!(source.contains("static uint64_t llg_path_limit_pool[24];"));
    assert!(source.contains("\"f.v:3:5\", .edge = 2, .condition = 1, .group = 1 }, "));
    assert!(source.contains("\"f.v:3:5\", .edge = 0, .ifnone = 1, .group = 1 } };"));
    assert!(source.contains("static const uint8_t llg_path_styles_0[] = { 3, 3,"));
    assert!(source.contains(
        "static const uint8_t* const llg_path_template_0_styles[] = { llg_path_styles_0 };"
    ));
    assert!(source.contains(
        "static const uint64_t* const llg_path_template_0_limits[] = { llg_path_limits_1, NULL };"
    ));
    assert!(source.contains(
        "    { 1u, 1u, llg_path_template_0_dest_paths, llg_path_template_0_styles, \
         llg_path_template_0_rows, llg_path_template_0_limits, llg_path_set_0__conditions, 1u },"
    ));
    assert!(source.contains("static void llg_path_set_0__conditions(sv4_t* out, void* context)"));
    let defaults = lifecycle(&source, "llg_model_storage_defaults");
    assert!(
        defaults.contains("llg_module_paths_configure(40u, 80u, 1, 0);"),
        "{defaults}"
    );
}

#[test]
fn timing_check_tables_are_emitted_only_for_designs_with_checks() {
    use crate::sim::ir::{
        IrTimingCheck, IrTimingCheckKind, IrTimingCheckOptions, IrTimingCheckSet, IrTimingEvent,
        IrTimingTerminal,
    };
    let plain = render(net_model(2, 1));
    assert!(!plain.contains("llg_timing"));

    let mut model = net_model(2, 1);
    model.signals.push(
        IrSignal::new(
            "G_tb_d".to_owned(),
            Some("tb.d".to_owned()),
            IrType::Packed {
                width: 4,
                signed: false,
                two_state: false,
            },
            None,
        )
        .unwrap(),
    );
    let signal = model.signals.len() - 1;
    let one_bit = |name: &str| {
        IrSignal::new(
            name.to_owned(),
            None,
            IrType::Packed {
                width: 1,
                signed: false,
                two_state: false,
            },
            None,
        )
        .unwrap()
    };
    model.signals.push(one_bit("G_tb_n"));
    model.signals.push(one_bit("llg_timing_doorbell"));
    model.timing_doorbell = Some(signal + 2);
    model.timing_checks.push(IrTimingCheckSet::new(
        "tb.u".to_owned(),
        vec![
            IrTimingTerminal::new(signal, 0, 1),
            IrTimingTerminal::new(signal, 1, 3),
        ],
        vec![IrTimingCheck::new(
            IrTimingCheckKind::Setup,
            IrTimingEvent::new(1, 0x23, None),
            IrTimingEvent::new(0, 0, None),
            10,
            -2,
            Some(0),
            "f.v:7:5".to_owned(),
            "$setup(d:\u{2}, posedge c:\u{1}, 10)".to_owned(),
        )],
        Vec::new(),
        vec![signal + 1],
    ));
    model.timing_check_options = IrTimingCheckOptions {
        checks: true,
        notifiers: true,
        messages: false,
        negative: false,
    };
    let source = render(model);
    // The set is a template plus per-instance references.
    assert!(source.contains("static llg_timing_check_set_t llg_timing_set_0;"));
    assert!(source.contains(
        "static const llg_timing_terminal_t llg_timing_template_0_terminals[] = { { .lsb = 0u, \
         .n_bits = 1u }, { .lsb = 1u, .n_bits = 3u } };"
    ));
    assert!(source.contains(
        "static const llg_timing_check_t llg_timing_template_0_checks[] = { { .kind = 1, \
         .reference = { .terminal = 1u, .edges = 35 }, .data = { .terminal = 0u, .edges = 0 }, \
         .limit = 10LL, .limit2 = -2LL, .notifier = 1u, .origin = \"f.v:7:5\", .text = \
         \"$setup(d:\\002, posedge c:\\001, 10)\" } };"
    ));
    assert!(source.contains(
        "    { 2u, llg_timing_template_0_terminals, 1u, llg_timing_template_0_checks, NULL, 0u, \
         1u, 0u, NULL },"
    ));
    // Terminal storages, then notifiers.
    assert!(source.contains(
        "static sv4_t* const llg_timing_values[] = {\n    &G_tb_d, &G_tb_d, &G_tb_n,\n};"
    ));
    assert!(source.contains("static llg_timing_check_t llg_timing_check_pool[1];"));
    assert!(source.contains("    { &llg_timing_set_0, \"tb.u\", 0u, NULL, NULL, 0u },"));
    let defaults = lifecycle(&source, "llg_model_storage_defaults");
    let layout = defaults.find("llg_timing_checks_layout(").unwrap();
    let configure = defaults.find("llg_timing_checks_configure(0);").unwrap();
    let doorbell = defaults
        .find("llg_timing_checks_doorbell(&llg_timing_doorbell);")
        .unwrap();
    let start = defaults
        .find("llg_timing_checks_start(llg_timing_sets[_llg_n].set);")
        .unwrap();
    assert!(layout < configure, "{defaults}");
    assert!(configure < doorbell && doorbell < start, "{defaults}");
}

#[test]
fn one_run_net_views_are_table_rows_without_storage() {
    let mut model = net_model(2, 3);
    model.net_groups[1].silent_slots = 2;
    let packed = |width| IrType::Packed {
        width,
        signed: width == 3,
        two_state: false,
    };
    // A one-run view (shuffled bindings), a view of two runs and a view with
    // an uncovered bit; each starts Z like an ungrouped net.
    // (name, width, bindings as (group, slot, signal bit, group bit))
    type View = (&'static str, u32, Vec<(usize, usize, u32, u32)>);
    let views: [View; 3] = [
        ("G_one", 3, vec![(1, 2, 2, 6), (1, 2, 0, 4), (1, 2, 1, 5)]),
        ("G_two", 2, vec![(0, 1, 0, 0), (1, 1, 1, 0)]),
        ("G_gap", 2, vec![(0, 0, 0, 9)]),
    ];
    for (name, width, bindings) in views {
        let mut signal = IrSignal::new(name.to_owned(), None, packed(width), None).unwrap();
        for (group, slot, signal_bit, group_bit) in bindings {
            signal.net_alias.push(IrNetAliasBinding {
                group,
                slot,
                signal_bit,
                group_bit,
            });
        }
        let sig = model.signals.len();
        model.signals.push(signal);
        let limbs = vec![0u64];
        model.init_steps.push(IrInitStep::SetScalar {
            sig,
            value: IrConst::packed(
                limbs.clone(),
                limbs,
                vec![(1u64 << width) - 1],
                width,
                width == 3,
                None,
            )
            .unwrap(),
        });
    }
    let source = render(model);
    // The one-run view is a zeroed descriptor and one row; its storage, part
    // array, descriptor initializer, table entries and start value are gone.
    assert!(source.contains("static llg_net_alias_t llg_net_alias_0;\n"));
    assert!(source.contains(
        "static const llg_net_view_t llg_net_views[1] = {\n    { &llg_net_alias_0, { &g_net_1, 2, 0, 4, 3 }, 1 },\n};\n"
    ));
    assert!(!source.contains("G_one"));
    // Silent member slots come from their own table, after the layout.
    assert!(source.contains("llg_net_silent[] = {\n    { &g_net_1, 2 },\n};\n"));
    assert!(lifecycle(&source, "llg_model_storage_defaults")
        .contains("llg_net_silent[_llg_n].net->silent_slots = llg_net_silent[_llg_n].slots;"));
    assert!(!source.contains("llg_net_alias_0__parts"));
    let defaults = lifecycle(&source, "llg_model_storage_defaults");
    let start = defaults
        .find(
            "llg_net_views_start(llg_net_views, sizeof(llg_net_views) / sizeof(llg_net_views[0]));",
        )
        .unwrap();
    // Views start after the nets and before the other aliases bind.
    assert!(defaults.find("llg_net_layout").unwrap() < start);
    assert!(start < defaults.find("llg_net_alias_bind").unwrap());
    assert!(lifecycle(&source, "llg_model_storage_destroy").contains(
        "llg_net_views_release(llg_net_views, sizeof(llg_net_views) / sizeof(llg_net_views[0]));"
    ));
    // The other views keep their storage, descriptors and start values.
    for (index, name) in [(1, "G_two"), (2, "G_gap")] {
        assert!(source.contains(&format!("sv4_t {name} = SV4_EMPTY;")));
        assert!(source.contains(&format!(
            "static llg_net_alias_t llg_net_alias_{index} = {{ &{name}, "
        )));
        assert!(source.contains(&format!("sv4_move(&{name}, ")));
    }
}

#[test]
fn models_without_one_run_views_have_no_view_table() {
    let source = render(net_model(2, 3));
    assert!(!source.contains("llg_net_view"));
    assert!(!source.contains("llg_net_silent"));
}
