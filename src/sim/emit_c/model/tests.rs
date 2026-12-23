use super::*;
use crate::sim::ir::{
    IrArray, IrConst, IrEvent, IrExpr, IrExprKind, IrProcess, IrShape, IrSignal, IrStmt,
};

fn packed_const(value: u64) -> IrExpr {
    IrExpr::new(
        IrExprKind::Const(IrConst {
            bits: vec![value],
            x: vec![0],
            z: vec![0],
            width: 64,
            signed: false,
            real: None,
            fill: None,
        }),
        64,
        false,
        None,
    )
}

#[test]
fn dpi_string_snapshots_precede_copyouts_and_preserve_borrowed_inputs() {
    use crate::sim::ir::{IrDpiImport, IrDpiType, IrFormal, IrFormalMode};

    for return_kind in 0..3 {
        let mut input = IrFormal::new(false, 1, false).unwrap();
        input.string = true;
        let mut inout = IrFormal::new(true, 1, false).unwrap();
        inout.string = true;
        inout.mode = IrFormalMode::Inout;
        let mut output = inout.clone();
        output.mode = IrFormalMode::Output;
        let mut function = IrFunc::new(
            "string_alias_thunk".to_owned(),
            if return_kind == 1 {
                Some(IrType::Packed {
                    width: 32,
                    signed: true,
                    two_state: true,
                })
            } else {
                None
            },
            vec![input, inout.clone(), output, inout],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        function.ret_string = return_kind == 0;
        // A DPI function, not a task (whose C result is the disable code).
        function.is_task = false;
        function.dpi = Some(IrDpiImport::new(
            "foreign_alias".to_owned(),
            false,
            false,
            vec![IrDpiType::String; 4],
            match return_kind {
                0 => Some(IrDpiType::String),
                1 => Some(IrDpiType::Int {
                    bytes: 4,
                    signed: true,
                }),
                _ => None,
            },
        ));
        let c = render_dpi_thunk(&IrModel::new("t".to_owned(), 1).unwrap(), &function).unwrap();
        let call = c.find("foreign_alias(").unwrap();
        let first_copyout = c.find("llg_string_move_take(o1, _dpi_s1)").unwrap();
        for idx in 1..=3 {
            let declaration = format!("*_dpi_s{idx} = (_dpi_o{idx}) ?");
            assert_eq!(c.matches(declaration.as_str()).count(), 1, "{c}");
            let snapshot = c.find(declaration.as_str()).unwrap();
            assert!(call < snapshot && snapshot < first_copyout, "{c}");
        }
        let last_copyout = c.find("llg_string_move_take(o3, _dpi_s3)").unwrap();
        let cleanup = c.find("llg_value_scopes_end_since(_dpi_mark)").unwrap();
        assert!(last_copyout < cleanup, "{c}");
        assert!(
            !c.contains("llg_string_destroy(&a0)"),
            "borrowed input: {c}"
        );
        assert!(c.contains("llg_owned_string_drop"), "{c}");
        if function.ret_string {
            let snapshot = c.find("*_dpi_string_ret = (_dpi_ret) ?").unwrap();
            assert!(call < snapshot && snapshot < first_copyout, "{c}");
            assert!(c.contains("llg_string_take(_dpi_string_ret)"), "{c}");
        } else {
            assert!(!c.contains("_dpi_string_ret"), "{c}");
        }
    }
}

/// SV `byte` is C `char` (IEEE 1800-2009 Table H.1), whose signedness the
/// ABI chooses: the prototype keeps `char`, and every foreign byte becomes an
/// SV value through the explicit sign extension, never a plain widening.
#[test]
fn dpi_byte_is_plain_char_and_sign_extended_explicitly() {
    use crate::sim::ir::{IrDpiImport, IrDpiType, IrFormal};

    let byte = IrDpiType::Int {
        bytes: 1,
        signed: true,
    };
    let unsigned_byte = IrDpiType::Int {
        bytes: 1,
        signed: false,
    };
    let mut function = IrFunc::new(
        "byte_thunk".to_owned(),
        Some(IrType::Packed {
            width: 8,
            signed: true,
            two_state: true,
        }),
        vec![
            IrFormal::new(false, 8, true).unwrap(),
            IrFormal::new(true, 8, true).unwrap(),
            IrFormal::new(true, 8, false).unwrap(),
        ],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    function.is_task = false;
    function.dpi = Some(IrDpiImport::new(
        "foreign_byte".to_owned(),
        false,
        false,
        vec![byte.clone(), byte.clone(), unsigned_byte],
        Some(byte),
    ));
    let prototype = dpi_external_prototype(&function).unwrap();
    assert!(
        prototype.contains("extern char foreign_byte(char p0, char *p1, uint8_t *p2);"),
        "{prototype}"
    );
    let thunk = render_dpi_thunk(&IrModel::new("t".to_owned(), 1).unwrap(), &function).unwrap();
    assert!(
        !thunk
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|word| word == "int8_t"),
        "{thunk}"
    );
    assert!(
        !thunk.contains("(int64_t)_dpi"),
        "a foreign char must not be widened by its own signedness: {thunk}"
    );
    assert!(
        thunk.contains("char _dpi_ret = foreign_byte((char)sv4_to_i64(*a0), &_dpi_o1, &_dpi_o2);"),
        "{thunk}"
    );
    assert!(
        thunk.contains("llg_dpi_byte_value(_dpi_o1), 8)")
            && thunk.contains("llg_dpi_byte_value(_dpi_ret), 8)"),
        "result and signed output: {thunk}"
    );
    assert!(thunk.contains("(uint64_t)_dpi_o2, 8, 0)"), "{thunk}");
    let helpers = dpi_helpers();
    assert!(
        helpers.contains("static int64_t llg_dpi_byte_value(char value) {")
            && helpers.contains("return (int64_t)((uint8_t)value ^ 0x80u) - 0x80;"),
        "{helpers}"
    );
}

/// A queue is to the thunk what a dynamic array is, with the queue's own
/// runtime type; the frontend admits no queue actual yet, so only this
/// component test reaches the form.
#[test]
fn component_dpi_open_array_over_a_queue_uses_the_queue_cells() {
    use crate::sim::ir::{
        IrContainer, IrContainerElement, IrContainerKind, IrDpiImport, IrDpiType, IrFormal,
        IrFormalMode,
    };

    let mut model = IrModel::new("t".to_owned(), 1).unwrap();
    let element = IrContainerElement::Packed {
        width: 32,
        signed: true,
        two_state: true,
    };
    for (name, kind, element) in [
        (
            "q",
            IrContainerKind::Queue {
                maximum_elements: None,
            },
            element.clone(),
        ),
        ("d", IrContainerKind::Dynamic, IrContainerElement::String),
    ] {
        model.containers.push(IrContainer {
            c_name: name.to_owned(),
            element,
            kind,
            initial_size: None,
            activation: true,
            class_field: None,
            receiver: None,
        });
    }
    let mut queue = IrFormal::new(true, 1, false).unwrap();
    queue.mode = IrFormalMode::Inout;
    queue.width = 0;
    queue.container = Some(0);
    let mut strings = IrFormal::new(false, 1, false).unwrap();
    strings.width = 0;
    strings.container = Some(1);
    let int = IrDpiType::Int {
        bytes: 4,
        signed: true,
    };
    let mut function = IrFunc::new(
        "open_thunk".to_owned(),
        None,
        vec![queue, strings],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    function.is_task = false;
    function.dpi = Some(IrDpiImport::new(
        "foreign_open".to_owned(),
        false,
        false,
        vec![
            IrDpiType::OpenDynamic {
                element: Box::new(int.clone()),
            },
            IrDpiType::OpenDynamic {
                element: Box::new(IrDpiType::String),
            },
        ],
        None,
    ));
    let prototype = dpi_external_prototype(&function).unwrap();
    assert!(
        prototype.contains(
            "extern void foreign_open(const svOpenArrayHandle p0, const svOpenArrayHandle p1);"
        ),
        "{prototype}"
    );
    let thunk = render_dpi_thunk(&model, &function).unwrap();
    for expected in [
        "llg_queue_t* _dpi_q0 = (llg_queue_t*)o0;",
        "llg_dpi_dynamic_level(&_dpi_t0, &llg_dpi_open_thunk_t0, _dpi_q0->size);",
        "llg_value_scope_begin_object(_dpi_t0.size ? _dpi_t0.size : 1u, NULL)",
        "llg_dpi_cells_to_c(&_dpi_t0, _dpi_q0->data, _dpi_q0->size, _dpi_b0);",
        "llg_dpi_open_t _dpi_h0 = { &_dpi_t0, 1, _dpi_b0 };",
        "const llg_dyn_value_array_t* _dpi_q1 = (const llg_dyn_value_array_t*)a1;",
        "llg_dpi_cells_from_c(&_dpi_t0, _dpi_b0, _dpi_q0->data, _dpi_q0->size);",
        "setjmp(_dpi_guard.jump)",
    ] {
        assert!(thunk.contains(expected), "missing `{expected}`: {thunk}");
    }
    assert!(
        thunk.contains(
            "llg_dpi_items_to_c(&_dpi_t1, _dpi_q1->element, _dpi_q1->data, _dpi_q1->size, _dpi_b1);"
        ) && thunk.contains(".kind = LLG_DPI_STRING, .size = sizeof(llg_dpi_open_thunk_c1)"),
        "{thunk}"
    );
    // The input is not read back.
    assert!(!thunk.contains("llg_dpi_items_from_c"), "{thunk}");

    // A layout that does not describe the formal's storage is an error, not
    // a table the runtime would have to refuse.
    function.dpi = Some(IrDpiImport::new(
        "foreign_open".to_owned(),
        false,
        false,
        vec![
            IrDpiType::OpenDynamic {
                element: Box::new(int),
            },
            IrDpiType::OpenDynamic {
                element: Box::new(IrDpiType::Real),
            },
        ],
        None,
    ));
    let error = render_dpi_thunk(&model, &function).unwrap_err();
    assert!(
        error.contains("DPI-C import `foreign_open` formal 1: DPI-C type Real does not match the storage of its formal"),
        "{error}"
    );
}

#[test]
fn only_catalog_models_mark_their_header() {
    let header = |model: IrModel| {
        let c = render(&ExecutionModel::lower(model).unwrap()).unwrap();
        c.lines()
            .take_while(|line| !line.starts_with("#include"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let catalog = IrModel::new("catalog".to_string(), 1).unwrap();
    assert!(catalog.vpi_catalog);
    assert!(header(catalog).contains(&"#define LLG_VPI_CATALOG 1".to_owned()));
    let mut plain = IrModel::new("plain".to_string(), 1).unwrap();
    plain.vpi_catalog = false;
    let c = render(&ExecutionModel::lower(plain).unwrap()).unwrap();
    assert!(!c.contains("LLG_VPI_CATALOG"), "{c}");
}

#[test]
fn non_waveform_model_has_no_waveform_integration() {
    let mut model = IrModel::new("plain".to_string(), 1).unwrap();
    // The per-delta mode needs a dump to mark.
    model.wave_deltas = true;
    let execution = ExecutionModel::lower(model).unwrap();
    let c = render(&execution).unwrap();

    assert!(!c.contains("#define LLG_WAVEFORM 1"));
    assert!(!c.contains("LLG_WAVE_DELTAS"));
    assert!(!c.contains("llg_wave.h"));
    assert!(!c.contains("llg_wave_model_init"));
    assert!(c.contains("llg_rt_init_with_args_and_precision(argc, argv, 1ULL)"));
    assert!(c.contains("#define LLG_MODEL_PROCESS_ABI 3"));
    assert!(!c.contains("LLG_MODEL_STACK_VALUES"));
    assert!(c.contains("int32_t llg_model_start(int32_t argc, char** argv)"));
    assert!(c.contains("int32_t llg_model_advance(void)"));
    assert!(c.contains("int32_t llg_model_close(void)"));
    assert!(c.contains("if (llg_model_close() != 0) status = 1;"));
    assert!(c.ends_with("    return status;\n}\n#endif\n"));
}

#[test]
fn waveform_model_emits_controls_hierarchy_and_final_time_close() {
    let controls = vec![
        IrStmt::WaveFile("trace\\\"name.vcd".to_string()),
        IrStmt::WaveDumpVars(crate::sim::ir::IrWaveDumpVars::new(
            0,
            vec!["top\u{1f}g[0]\u{1f}value".to_string()],
        )),
        IrStmt::WaveOn,
        IrStmt::WaveOff,
        IrStmt::WaveDumpAll,
        IrStmt::WaveFlush,
        IrStmt::WaveLimit(packed_const(4096)),
    ];
    let mut model = IrModel::new("top".to_string(), 10).unwrap();
    model.waveform = true;
    model.signals = vec![
        IrSignal {
            fixed_default: None,
            c_name: "G_top_g_0__value".to_string(),
            hdl_name: Some("top\u{1f}g[0]\u{1f}value".to_string()),
            ty: IrType::Packed {
                width: 12,
                signed: false,
                two_state: false,
            },
            net_driver: None,
            net_alias: Vec::new(),
            alias: None,
            omit: false,
        },
        IrSignal {
            fixed_default: None,
            c_name: "g_net_0.resolved".to_string(),
            hdl_name: Some("top\u{1f}alias".to_string()),
            ty: IrType::Packed {
                width: 1,
                signed: false,
                two_state: false,
            },
            net_driver: Some((0, 0)),
            net_alias: Vec::new(),
            alias: None,
            omit: false,
        },
        IrSignal {
            fixed_default: None,
            c_name: "D_top_r".to_string(),
            hdl_name: Some("top\u{1f}r".to_string()),
            ty: IrType::Real { shortreal: false },
            net_driver: None,
            net_alias: Vec::new(),
            alias: None,
            omit: false,
        },
        IrSignal {
            fixed_default: None,
            c_name: "llg_synthetic_0".to_string(),
            hdl_name: None,
            ty: IrType::Packed {
                width: 1,
                signed: false,
                two_state: false,
            },
            net_driver: None,
            net_alias: Vec::new(),
            alias: None,
            omit: false,
        },
    ];
    model.net_groups = vec![crate::sim::ir::IrNetGroup {
        c_name: "g_net_0".to_string(),
        width: 1,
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
    }];
    model.arrays = vec![IrArray {
        cell_names: crate::sim::ir::IrCellNames::Indexed,
        activation: false,
        descriptor: false,
        net: None,
        net_elements: Vec::new(),
        element_default: None,
        initial_cells: None,
        element_uninitialized: None,
        c_name: "G_top_mem".to_string(),
        hdl_name: "top\u{1f}mem".to_string(),
        elem_width: 8,
        signed: false,
        two_state: false,
        real: false,
        shortreal: false,
        dims: vec![(3, 2)],
        total: 2,
        sampled_image: false,
        contents_marker: false,
        cell_waits: false,
        bound: false,
    }];
    model.processes = vec![IrProcess {
        c_name: "p_top_initial_0".to_string(),
        label: "top.initial".to_string(),
        kind: crate::sim::ir::IrProcessKind::Synthetic,
        shape: IrShape::RunOnce,
        writes: Vec::new(),
        pre_fns: Vec::new(),
        body: controls,
        program: None,
        instance: None,
        checker: false,
        origin: crate::sim::semantic::Origin::Synthetic {
            reason: "emitter fixture".to_owned(),
        },
        callback_host: false,
        armed: false,
        continuous: None,
    }];
    model.spawns = vec!["p_top_initial_0".to_string()];

    let mut deltas = model.clone();
    let execution = ExecutionModel::lower(model).unwrap();
    let c = render(&execution).unwrap();

    // The per-delta dump is marked for the model build (S47-D15).
    assert!(!c.contains("LLG_WAVE_DELTAS"));
    deltas.wave_deltas = true;
    let marked = render(&ExecutionModel::lower(deltas).unwrap()).unwrap();
    assert_eq!(marked.matches("#define LLG_WAVE_DELTAS 1").count(), 1);
    assert_eq!(marked.replace("#define LLG_WAVE_DELTAS 1\n", ""), c);

    assert_eq!(c.matches("#define LLG_WAVEFORM 1").count(), 1);
    assert!(c.contains("#include \"llg_wave.h\""));
    assert!(c.contains("llg_wave_file(\"trace\\\\\\\"name.vcd\", llg_time());"));
    assert!(c.contains("llg_wave_dumpvars_select(llg_time(), 0u"));
    assert!(c.contains("const char* _llg_wave_names_"));
    assert!(c.contains("(const char*[]){ \"top\\037g[0]\\037value\" }"));
    assert!(c.contains("llg_wave_on(llg_time());"));
    assert!(c.contains("llg_wave_off(llg_time());"));
    assert!(c.contains("llg_wave_dumpall(llg_time());"));
    assert!(c.contains("llg_wave_flush(llg_time());"));
    assert!(c.contains("llg_wave_limit(sv4_to_u64("));
    assert!(c.contains("llg_wave_model_init(10ULL)"));
    // Registrations are direct calls or rows of a startup table, whose loop
    // still aborts startup on failure; each keeps name, storage and width.
    assert!(c.contains("llg_wave_register_sv4("));
    assert!(c.contains("!= 0) goto start_failed;"));
    assert!(c.contains("\"top\\037g[0]\\037value\", &G_top_g_0__value, 12"));
    assert!(c.contains("\"top\\037alias\", &g_net_0.resolved, 1"));
    assert!(c.contains("\"top\\037r\", &D_top_r"));
    assert!(!c.contains("\"llg_synthetic_0\""));
    assert!(c.contains("\"top\\037mem[3]\", &G_top_mem[0], 8"));
    assert!(c.contains("\"top\\037mem[2]\", &G_top_mem[1], 8"));
    assert!(c.contains("llg_spawn_final(llg_wave_capture_final_time"));
    assert!(c.contains("llg_wave_close(llg_model_done ? llg_wave_final_time : llg_time())"));
    let wave_close = c.find("status = llg_wave_close(").unwrap();
    let teardown = c[wave_close..]
        .find("llg_model_storage_destroy();")
        .unwrap()
        + wave_close;
    assert!(
        wave_close < teardown,
        "wave writer must finish before model values are destroyed"
    );
}

#[test]
fn sparse_array_reads_fail_closed_in_legacy_fragments() {
    let mut model = IrModel::new("top".into(), 1).unwrap();
    model.arrays.push(
        IrArray::new(
            "large".into(),
            "top.large".into(),
            8,
            false,
            vec![(0, 4096)],
        )
        .unwrap(),
    );
    let read = IrExpr::new(
        IrExprKind::ArrayRead {
            arr: 0,
            indices: vec![packed_const(0)],
            elem_sel: crate::sim::ir::IrElemSel::Whole,
        },
        8,
        false,
        None,
    );
    let effects = crate::sim::execution::EffectSummaries::new(&model);
    let context = RCtx {
        value_backend: crate::sim::value_backend::ValueBackend::Legacy,
        constants: None,
        sampled_reads: &crate::sim::emit_c::SampledReads::default(),
        model: &model,
        effects: &effects,
        func: None,
        sampled: false,
        activation_label: None,
    };
    let error = crate::sim::emit_c::expressions::render_expr_impl(&context, &read)
        .err()
        .expect("descriptor fragment must reject");
    assert!(error.to_string().contains("owned whole-model"));
}

#[test]
fn component_strength_view_descriptor_is_validated_and_emitted() {
    let signal = |c_name: &str, width: u32, two_state: bool, net_driver| IrSignal {
        fixed_default: None,
        c_name: c_name.to_string(),
        hdl_name: None,
        ty: IrType::Packed {
            width,
            signed: false,
            two_state,
        },
        net_driver,
        net_alias: Vec::new(),
        alias: None,
        omit: false,
    };
    let model_with = |view: IrSignal| {
        let mut model = IrModel::new("top".to_string(), 1).unwrap();
        model.signals = vec![signal("g_net_0.resolved", 2, false, Some((0, 0))), view];
        model.net_groups = vec![crate::sim::ir::IrNetGroup {
            c_name: "g_net_0".to_string(),
            width: 2,
            signed: false,
            kind: crate::sim::ir::IrNetKind::Wire,
            n_drivers: 1,
            driver_strengths: vec![(6, 6)],
            propagation_delay: None,
            propagation_segments: Vec::new(),
            starts_unknown: false,
            driven_runs: Vec::new(),
            runtime_delay: false,
            strength_view: Some(1),
            silent_slots: 0,
            plain: false,
            stored_cell: None,
        }];
        model
    };
    let model = model_with(signal("g_net_0__strength", 16, true, None));
    model.validate().unwrap();
    let c = render(&ExecutionModel::lower(model).unwrap()).unwrap();
    assert!(c.contains("g_net_0.strength = &g_net_0__strength;"));
    assert!(c.contains("llg_net_strength_reset(net);"));
    for invalid in [
        signal("g_net_0__strength", 16, false, None),
        signal("g_net_0__strength", 8, true, None),
    ] {
        let error = model_with(invalid).validate().unwrap_err();
        assert!(error.to_string().contains("strength_view"), "{error}");
    }
    assert!(
        model_with(signal("g_net_0__strength", 16, true, Some((0, 0))))
            .validate()
            .is_err()
    );
    let mut dangling = model_with(signal("g_net_0__strength", 16, true, None));
    dangling.net_groups[0].strength_view = Some(9);
    assert!(dangling.validate().is_err());
}

#[test]
fn unreferenced_activation_descriptor_tables_are_omitted() {
    let tables = vec![
        (
            "S_a_llg_value_".to_owned(),
            "static const llg_value_desc_t S_a_llg_value_desc_0;\n".to_owned(),
        ),
        (
            "S_b_llg_value_".to_owned(),
            "static const llg_value_desc_t S_b_llg_value_desc_0;\nstatic const llg_value_desc_t S_b_llg_value_desc_1;\n".to_owned(),
        ),
        (
            "S_c_llg_value_".to_owned(),
            "static const llg_value_desc_t S_c_llg_value_desc_0;\n".to_owned(),
        ),
    ];
    // `S_b` is used only through a child table; the label string of `S_c`
    // and the lookalike `S_a_llg_value_desc_00` are not uses.
    let rendered = "f(&S_b_llg_value_desc_1, \"S_c\");\nS_a_llg_value_desc_00 = 0;\n";
    assert_eq!(referenced_descriptor_tables(rendered, &tables), tables[1].1);
    assert!(referenced_descriptor_tables(rendered, &[]).is_empty());
}

#[test]
fn event_array_tables_stay_only_where_an_element_is_selected() {
    let mut model = IrModel::new("events".to_owned(), 1).unwrap();
    for name in ["E_tb_aZl0", "E_tb_bZl0"] {
        model.events.push(IrEvent::new(name.to_owned()));
    }
    for (name, element) in [("E_tb_a", 0), ("E_tb_b", 1)] {
        model.events.push(IrEvent::new_array(
            name.to_owned(),
            vec![(0, 0)],
            vec![element],
        ));
    }
    let tables = event_array_tables(&model);
    assert_eq!(tables.len(), 2);
    let rendered = "E_tb_aZl0.object = &E_tb_aZl0__object;\n\
                    llg_event_array_select(E_tb_b__elements, 1ULL, E_tb_b__left, E_tb_b__right, i, 1);\n";
    assert_eq!(referenced_descriptor_tables(rendered, &tables), tables[1].1);
}

/// Every whole model defines the owned drop helpers, but a model without
/// strings, processes or detached frames calls none of them. Each definition
/// must still be referenced, or clang's `-Wunused-function` rejects the model
/// under `-Werror`.
#[test]
fn owned_drop_helpers_are_referenced_by_a_model_that_needs_none() {
    let model = IrModel::new("plain".to_string(), 1).unwrap();
    let execution = ExecutionModel::lower(model).unwrap();
    let c = render(&execution).unwrap();
    let identifiers = identifiers_anywhere(&c, 1).collect::<Vec<_>>();
    let helpers = c
        .lines()
        .filter_map(|line| line.strip_prefix("static void "))
        .filter_map(|rest| rest.split_once("(void* p)").map(|(name, _)| name))
        .filter(|name| name.starts_with("llg_owned_") && name.ends_with("_drop"))
        .collect::<Vec<_>>();
    assert!(helpers.contains(&"llg_owned_frame_drop"), "{c}");
    for helper in helpers {
        let uses = identifiers.iter().filter(|name| **name == helper).count();
        assert!(uses > 1, "{helper} is defined but never referenced:\n{c}");
    }
}

/// `llg_class_id` tests the checked handle before reading its class id, so a
/// null handle reaching it cannot dereference NULL after the report.
#[test]
fn class_id_guards_a_null_handle_before_reading_it() {
    let mut model = IrModel::new("class_id".to_owned(), 1).unwrap();
    model.classes.push(crate::sim::ir::IrClass {
        c_name: "only".to_owned(),
        base: None,
        fields: Vec::new(),
        rank: 0,
    });
    let mut out = String::new();
    classes::render_class_decls(&model, &mut out);
    let body = out
        .split("static uint32_t llg_class_id(void* object) {")
        .nth(1)
        .and_then(|rest| rest.split("\n}\n").next())
        .expect("llg_class_id is rendered");
    let guard = body
        .find("if (!checked) return LLG_CLASS_NO_OBJECT;")
        .expect("llg_class_id guards a null handle");
    let read = body
        .find("checked->class_id")
        .expect("llg_class_id reads the class id");
    assert!(guard < read, "{body}");
    assert!(out.contains("#define LLG_CLASS_NO_OBJECT (UINT32_MAX - 1u)"));
}
