//! Structural checks and an opt-in end-to-end C-toolchain smoke test.
use super::*;

mod arm_arrays;
mod array_conditionals;
mod assertion_batches;
mod cached_frame_fields;
mod cancellation_points;
mod case_dispatch;
mod compact_names;
mod conditional_chains;
mod conditional_records;
mod constant_assertions;
mod debug_poison;
mod event_captures;
mod fixed_array_reductions;
mod frame_cells;
mod frame_scopes;
mod instance_sharing;
mod narrow_owners;
mod narrow_trees;
mod narrow_xforms;
mod net_storage;
mod outline;
mod repeated_values;
mod sampled_reads;
mod sequential_predicates;
mod wide_trees;
use crate::sim::execution::ExecutionModel;

/// The rows of the registration tables named `prefix` in `source`, in
/// order, each the text of its designated initializers with its reference
/// fields replaced by the expressions their table stores (`&G_clk`, a
/// function) and its text fields by their strings in quotes.
fn registration_rows(source: &str, prefix: &str) -> Vec<String> {
    const REFERENCES: &[&str] = &[
        "value",
        "value_image",
        "real",
        "real_image",
        "cells",
        "image",
        "real_cells",
        "signal",
        "gate",
        "chunk",
        "disable",
        "antecedent",
        "consequent",
        "abort_condition",
        "pass_desc",
        "fail_desc",
        "extra",
        "solve",
        "assumes",
    ];
    const TEXTS: &[&str] = &["label", "location", "scope"];
    // The clock of a sampled clock row is its identity.
    let references = |name: &str| {
        REFERENCES.contains(&name) || (name == "clock" && prefix != "llg_reg_sampled_clock")
    };
    let mut rows = Vec::new();
    let mut table = None;
    for line in source.lines() {
        let Some(at) = line.find(&format!(" {prefix}_rows_")) else {
            if table.is_some() && line == "};" {
                table = None;
            } else if let Some(index) = table {
                let row = line.trim().trim_start_matches("{ ").trim_end_matches(" },");
                let stores = registration_stores(source, prefix, index);
                let pool = registration_pool(source, prefix, index);
                let fields = row
                    .split(", ")
                    .map(|field| {
                        let (name, value) = field.split_once(" = ").unwrap();
                        let name = name.trim_start_matches('.');
                        let index = || value.trim_end_matches('u').parse::<usize>().unwrap() - 1;
                        if references(name) {
                            format!(".{name} = {}", stores[index()])
                        } else if TEXTS.contains(&name) {
                            let text = &pool[index()..];
                            let end = text.iter().position(|byte| *byte == 0).unwrap();
                            format!(".{name} = {:?}", String::from_utf8_lossy(&text[..end]))
                        } else {
                            field.to_owned()
                        }
                    })
                    .collect::<Vec<_>>();
                rows.push(fields.join(", "));
            }
            continue;
        };
        if line.contains("static const ") && line.ends_with("= {") {
            let rest = &line[at + prefix.len() + 7..];
            table = Some(rest[..rest.find('[').unwrap()].parse::<usize>().unwrap());
        }
    }
    rows
}

/// What the reference function of table `index` of `prefix` stores, by
/// reference, without the conversion.
fn registration_stores(source: &str, prefix: &str, index: usize) -> Vec<String> {
    let opening = format!(" {prefix}_refs_{index}(volatile llg_reg_ref_t* refs) {{");
    let Some(start) = source.find(&opening) else {
        return Vec::new();
    };
    source[start..]
        .lines()
        .skip(1)
        .take_while(|line| *line != "}")
        .enumerate()
        .map(|(at, line)| {
            let store = line
                .trim()
                .strip_prefix(&format!("refs[{at}]."))
                .unwrap()
                .trim_end_matches(';');
            let (_, value) = store.split_once(" = ").unwrap();
            value
                .trim_start_matches("(void*)")
                .trim_start_matches("(llg_reg_fn)")
                .to_owned()
        })
        .collect()
}

/// The pool bytes of table `index` of `prefix`.
fn registration_pool(source: &str, prefix: &str, index: usize) -> Vec<u8> {
    let opening = format!(" {prefix}_pool_{index}[");
    let Some(start) = source.find(&opening) else {
        return Vec::new();
    };
    let mut pool = Vec::new();
    for line in source[start..].lines().skip(1) {
        let literal = line.trim().trim_end_matches(';');
        let bytes = &literal.as_bytes()[1..literal.len() - 1];
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] == b'\\' {
                let digits = std::str::from_utf8(&bytes[at + 1..at + 4]).unwrap();
                pool.push(u8::from_str_radix(digits, 8).unwrap());
                at += 4;
            } else {
                pool.push(bytes[at]);
                at += 1;
            }
        }
        if line.ends_with(';') {
            break;
        }
    }
    pool.push(0);
    pool
}

/// Field `name` of a registration row, without its designator.
fn row_field<'a>(row: &'a str, name: &str) -> Option<&'a str> {
    row.split(", ").find_map(|field| {
        field
            .strip_prefix('.')?
            .strip_prefix(name)?
            .strip_prefix(" = ")
    })
}

#[test]
fn identifier_use_count_ignores_string_contents() {
    let names = std::collections::HashSet::from(["local", "use", "other"]);
    let counts = identifier_counts("int local = 0; use(local); \"local other\"", &names);
    assert_eq!(counts.get("local"), Some(&2));
    assert_eq!(counts.get("use"), Some(&1));
    assert_eq!(counts.get("other"), None);
}

#[test]
fn call_paths_are_rewritten_as_whole_members() {
    let flattened = std::collections::HashMap::from([
        ("u0.b1.calls.c1".to_owned(), "calls1.c1".to_owned()),
        ("u0.b1.calls.c10".to_owned(), "calls1.c10".to_owned()),
    ]);
    assert_eq!(
        rewrite_call_paths(
            "f(&F->u0.b1.calls.c1.field, &F->u0.b1.calls.c10, F->u0.b1.calls.c11, G->u0.b1.calls.c1);",
            &flattened,
        ),
        "f(&F->calls1.c1.field, &F->calls1.c10, F->u0.b1.calls.c11, G->u0.b1.calls.c1);"
    );
}

#[test]
fn native_use_checks_look_only_after_the_declaration() {
    let marker = |name: &str| format!("{NATIVE_USE_MARKER}{name}{NATIVE_USE_MARKER_END}");
    let code = format!(
        "int a;\n{}int b;\n{}use(a);\nint c;\n{}puts(\"c\");\n",
        marker("a"),
        marker("b"),
        marker("c")
    );
    assert_eq!(
        resolve_native_uses(&code),
        "int a;\nint b;\n    (void)sizeof(b);\nuse(a);\nint c;\n    (void)sizeof(c);\nputs(\"c\");\n"
    );
}

#[test]
fn a_suspension_is_found_by_the_name_before_its_parenthesis() {
    for text in [
        "LLG_CO_AWAIT(co, ch, 3, x);",
        "if (x) LLG_CO_CALL_ARENA(co, ch, 1, y);",
        "llg_join(a);",
    ] {
        assert!(is_runtime_suspension(text), "{text}");
    }
    for text in ["llg_join = 1;", "llg_join_any(a);", "LLG_CO_CALLS(x);", ""] {
        assert!(!is_runtime_suspension(text), "{text}");
    }
}

mod group1_repairs;
mod inside_values;
mod native_boundaries;
mod native_values;
mod nextest_regressions;
mod packed_formals;
mod packed_selections;
mod pattern_modes;
mod private_helpers;
mod review_regressions;
mod static_outputs;
mod tagged_guards;
mod tagged_signed;
mod toolchain;
mod value_traffic;

/// Byte offset of the destination-passing clone of `source` (an address
/// expression): `sv4_copy(<destination>, <source>);`.
fn find_copy(body: &str, source: &str) -> Option<usize> {
    let suffix = format!(", {source});");
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let statement = line.trim();
        if statement.starts_with("sv4_copy(") && statement.ends_with(&suffix) {
            return Some(offset + line.len() - line.trim_start().len());
        }
        offset += line.len();
    }
    None
}

fn number(value: u64, width: u32) -> IrExpr {
    let count = width.div_ceil(64) as usize;
    let mut bits = vec![0; count];
    bits[0] = value;
    IrExpr::new(
        IrExprKind::Const(IrConst {
            bits,
            x: vec![0; count],
            z: vec![0; count],
            width,
            signed: false,
            real: None,
            fill: None,
        }),
        width,
        false,
        None,
    )
}

fn add(a: IrExpr, b: IrExpr, width: u32) -> IrExpr {
    IrExpr::new(
        IrExprKind::Bin {
            op: IrBinOp::Add,
            a: Box::new(a),
            b: Box::new(b),
        },
        width,
        false,
        None,
    )
}

fn numeric_model() -> IrModel {
    let mut model = IrModel::new("owned_numeric".to_owned(), 1).unwrap();
    let ty = IrType::Packed {
        width: 65,
        signed: false,
        two_state: false,
    };
    model
        .signals
        .push(IrSignal::new("G_value".to_owned(), None, ty, None).unwrap());
    let formal = IrExpr::new(IrExprKind::FormalRead(0), 65, false, None);
    model.funcs.push(IrFunc::new(
        "f_increment".to_owned(),
        Some(ty),
        vec![IrFormal::new(false, 65, false).unwrap()],
        Vec::new(),
        Vec::new(),
        vec![IrStmt::Return {
            value: Some(Box::new(add(formal, number(1, 65), 65))),
        }],
    ));
    let read = IrExpr::new(IrExprKind::SigRead(0), 65, false, None);
    let call = IrExpr::new(
        IrExprKind::CallFn(Box::new(IrCallExpr::new(
            0,
            vec![IrCallArg::Val(read.clone())],
            IrDepth::PROC,
            false,
        ))),
        65,
        false,
        None,
    );
    model.processes.push(IrProcess::new(
        "p_numeric".to_owned(),
        "numeric".to_owned(),
        IrShape::RunOnce,
        Vec::new(),
        vec![
            IrStmt::Assign {
                lhs: IrLhs::Whole(0),
                rhs: number(7, 65),
                nba: false,
            },
            IrStmt::Repeat {
                count: number(1000, 32),
                body: vec![IrStmt::Assign {
                    lhs: IrLhs::Whole(0),
                    rhs: call,
                    nba: false,
                }],
            },
            IrStmt::Display {
                fmt: "\"%0d\"".to_owned(),
                args: vec![(read, false)],
                newline: true,
                default_radix: IrDisplayRadix::Decimal,
            },
        ],
    ));
    model.spawns.push("p_numeric".to_owned());
    model
}

#[test]
fn expressions_sequence_owners_and_reuse_slots() {
    let model = IrModel::new("test".to_owned(), 1).unwrap();
    let ctx = RCtx {
        value_backend: crate::sim::value_backend::ValueBackend::Legacy,
        model: &model,
        effects: &crate::sim::execution::EffectSummaries::new(&model),
        func: None,
        sampled: false,
        activation_label: None,
        constants: None,
        sampled_reads: &SampledReads::default(),
    };
    let mut frame = Frame::new(&ctx);
    let expression = add(add(number(3, 65), number(4, 65), 65), number(5, 65), 65);
    for _ in 0..100 {
        let result = frame.expression(&expression).unwrap();
        frame.discard(result);
        assert!(frame.slots.iter().all(|used| !used));
    }
    assert_eq!(frame.slots.len(), 2);
    assert!(frame
        .prologue()
        .contains("llg_value_scope_begin_temporaries(2)"));
    assert!(!frame.body().contains("({"));
    assert!(!frame.body().contains("sv4_add(sv4_"));
    assert!(frame.body().contains("sv4_destroy(&_llg_t[1])"));
}

#[test]
fn conditional_fill_arms_are_owned_and_context_sized() {
    let model = IrModel::new("test".to_owned(), 1).unwrap();
    let ctx = RCtx {
        value_backend: crate::sim::value_backend::ValueBackend::Legacy,
        model: &model,
        effects: &crate::sim::execution::EffectSummaries::new(&model),
        func: None,
        sampled: false,
        activation_label: None,
        constants: None,
        sampled_reads: &SampledReads::default(),
    };
    let mut frame = Frame::new(&ctx);
    let expression = IrExpr::new(
        IrExprKind::Mux {
            sel: Box::new(number(1, 1)),
            a: Box::new(IrExpr::new(IrExprKind::Fill(1), 1, false, Some(1))),
            b: Box::new(number(0, 65)),
        },
        65,
        false,
        None,
    );
    let result = frame.expression(&expression).unwrap();
    frame.discard(result);
    assert!(frame.body().contains("sv4_fill_to(&_llg_t[2], 1, 65, 0);"));
    assert!(frame.body().contains("sv4_mux_to("));
    assert!(frame.body().contains("sv4_move("));
    assert!(!frame.body().contains("({"));
}

#[test]
fn case_equality_conditional_has_no_ambiguous_arm() {
    let model = IrModel::new("test".to_owned(), 1).unwrap();
    let ctx = RCtx {
        value_backend: crate::sim::value_backend::ValueBackend::Legacy,
        model: &model,
        effects: &crate::sim::execution::EffectSummaries::new(&model),
        func: None,
        sampled: false,
        activation_label: None,
        constants: None,
        sampled_reads: &SampledReads::default(),
    };
    let mut frame = Frame::new(&ctx);
    let expression = IrExpr::new(
        IrExprKind::Mux {
            sel: Box::new(IrExpr::new(
                IrExprKind::Bin {
                    op: IrBinOp::CaseEq,
                    a: Box::new(number(1, 65)),
                    b: Box::new(number(2, 65)),
                },
                1,
                false,
                None,
            )),
            a: Box::new(number(3, 65)),
            b: Box::new(number(4, 65)),
        },
        65,
        false,
        None,
    );
    let result = frame.expression(&expression).unwrap();
    frame.discard(result);
    assert!(!frame.body().contains("sv4_mux"));
    assert_eq!(frame.body().matches("} else").count(), 1);
}

#[test]
fn model_has_dynamic_start_close_and_no_width_abi() {
    let execution = ExecutionModel::lower(numeric_model()).unwrap();
    let source = super::super::model::render(&execution).unwrap();
    assert!(source.contains("#define LLG_MODEL_VALUE_ABI 5"));
    assert!(source.contains("sv4_t G_value = SV4_EMPTY;"));
    assert!(source.contains("sv4_copy(_llg_result, "));
    assert!(source.contains("int32_t llg_model_start("));
    assert!(source.contains("if (llg_rt_is_suspended()) return 2;"));
    assert!(source.contains("llg_rt_cleanup();\n    llg_model_storage_destroy();"));
    assert!(source.contains("#ifndef LLG_MODEL_NO_MAIN"));
    assert!(!source.contains("LLG_MODEL_MAX_WIDTH"));
    assert!(!source.contains("({"));
}

#[test]
fn unmigrated_opaque_expression_is_rejected_not_rendered() {
    let mut model = numeric_model();
    model.processes[0].body = vec![IrStmt::Assign {
        lhs: IrLhs::Whole(0),
        nba: false,
        rhs: IrExpr::new(
            IrExprKind::Verbatim {
                code: "old_untracked_result()".to_owned(),
                width: 65,
                signed: false,
            },
            65,
            false,
            None,
        ),
    }];
    let execution = ExecutionModel::lower(model).unwrap();
    let error = super::super::model::render(&execution)
        .unwrap_err()
        .to_string();
    assert!(error.contains("opaque C expressions"), "{error}");
    assert!(error.contains("no C model was emitted"), "{error}");
}

#[test]
fn emission_failures_are_located_at_the_nearest_ir_position() {
    let opaque = || IrStmt::Assign {
        lhs: IrLhs::Whole(0),
        nba: false,
        rhs: IrExpr::new(
            IrExprKind::Verbatim {
                code: "old_untracked_result()".to_owned(),
                width: 65,
                signed: false,
            },
            65,
            false,
            None,
        ),
    };
    let source = |line| crate::sim::semantic::Origin::Source {
        path: "t.sv".into(),
        line,
        column: 3,
        end_line: line,
        end_column: 9,
        logical: None,
    };
    let fail = |model: IrModel| {
        super::super::model::render(&ExecutionModel::lower(model).unwrap()).unwrap_err()
    };
    // A synthetic process origin has no position.
    let mut model = numeric_model();
    model.processes[0].body = vec![opaque()];
    assert_eq!(fail(model.clone()).location(), None);
    // The procedure locates a failure in its body...
    model.processes[0].origin = source(2);
    let error = fail(model.clone());
    assert_eq!(error.location(), Some("t.sv:2:3"));
    assert!(error.detail().contains("opaque C expressions"), "{error}");
    assert!(!crate::sim::located::is_located(error.detail()));
    // ...unless a located statement inside it is nearer.
    model.processes[0].body = vec![opaque().with_origin(source(5))];
    let error = fail(model);
    assert_eq!(error.location(), Some("t.sv:5:3"));
    // The lowering driver receives the location framed for `CodegenError`.
    let detail = error.detail().to_owned();
    let framed: String = error.into();
    assert_eq!(
        crate::sim::located::take_location(framed),
        (detail, Some("t.sv:5:3".to_owned()))
    );
}

#[test]
fn declaration_calls_remain_rejected_outside_coroutine_context() {
    let model = numeric_model();
    let ctx = RCtx {
        value_backend: crate::sim::value_backend::ValueBackend::Legacy,
        model: &model,
        effects: &crate::sim::execution::EffectSummaries::new(&model),
        func: None,
        sampled: false,
        activation_label: None,
        constants: None,
        sampled_reads: &SampledReads::default(),
    };
    let mut frame = Frame::new(&ctx);
    frame.allow_calls = false;
    let call = IrExpr::new(
        IrExprKind::CallFn(Box::new(IrCallExpr::new(
            0,
            vec![IrCallArg::Val(number(3, 65))],
            IrDepth::PROC,
            false,
        ))),
        65,
        false,
        None,
    );
    assert!(frame
        .expression(&call)
        .err()
        .unwrap()
        .contains("declaration initialization"));
}

#[test]
fn structured_owned_model_executes_numeric_loop() {
    if !crate::sim::build::cmake_available() {
        eprintln!("SKIP: CMake is unavailable");
        return;
    }
    let execution = ExecutionModel::lower(numeric_model()).unwrap();
    let source = super::super::model::render(&execution).unwrap();
    let directory = toolchain::Directory::new("numeric");
    let binary =
        crate::sim::build::build_model_cmake(directory.path(), &[("model.c", &source)]).unwrap();
    let result = toolchain::execute(&binary);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), "1007");
}

#[test]
fn structured_owned_model_reinitializes_with_host() {
    if !crate::sim::build::cmake_available() {
        eprintln!("SKIP: CMake is unavailable");
        return;
    }
    let mut model = numeric_model();
    model.signals.push(
        IrSignal::new(
            "G_wide".to_owned(),
            None,
            IrType::Packed {
                width: (1 << 20) - 1,
                signed: false,
                two_state: false,
            },
            None,
        )
        .unwrap(),
    );
    let execution = ExecutionModel::lower(model).unwrap();
    let source = super::super::model::render(&execution).unwrap().replacen(
        "#define LLG_MODEL_VALUE_ABI 5",
        "#define LLG_MODEL_VALUE_ABI 5\n#define LLG_MODEL_NO_MAIN 1",
        1,
    );
    let host = r#"
int llg_model_start(int argc, char** argv);
int llg_model_advance(void);
int llg_model_close(void);
int main(void) {
    if (llg_model_advance() != 1 || llg_model_close() != 0) return 10;
    for (unsigned cycle = 0; cycle < 16; ++cycle) {
        if (llg_model_start(0, 0) != 0) return 11;
        if (llg_model_start(0, 0) != 1) return 12;
        if (llg_model_advance() != 0) return 13;
        if (llg_model_advance() != 0) return 14;
        if (llg_model_close() != 0 || llg_model_close() != 0) return 15;
    }
    return 0;
}
"#;
    let directory = toolchain::Directory::new("host");
    let binary = crate::sim::build::build_model_cmake(
        directory.path(),
        &[("model.c", &source), ("host.c", host)],
    )
    .unwrap();
    let result = toolchain::execute(&binary);
    assert!(
        result.status.success(),
        "host status={:?}: {}",
        result.status,
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&result.stdout), "1007\n".repeat(16));
}

#[test]
fn evaluator_callbacks_reject_side_effect_capable_calls() {
    let mut model = numeric_model();
    model.funcs[0].automatic = true;
    model.funcs[0].body.insert(
        0,
        IrStmt::Assign {
            lhs: IrLhs::Whole(0),
            rhs: number(9, 65),
            nba: false,
        },
    );
    let ctx = RCtx {
        value_backend: crate::sim::value_backend::ValueBackend::Legacy,
        model: &model,
        effects: &crate::sim::execution::EffectSummaries::new(&model),
        func: None,
        sampled: false,
        activation_label: None,
        constants: None,
        sampled_reads: &SampledReads::default(),
    };
    let mut frame = Frame::new(&ctx);
    frame.read_only_callback = true;
    let call = IrExpr::new(
        IrExprKind::CallFn(Box::new(IrCallExpr::new(
            0,
            vec![IrCallArg::Val(number(3, 65))],
            IrDepth::PROC,
            false,
        ))),
        65,
        false,
        None,
    );
    let error = frame
        .expression(&add(number(1, 65), call, 65))
        .err()
        .unwrap();
    assert!(
        error.contains("side-effect-capable evaluator expressions"),
        "{error}"
    );
}

#[test]
fn event_array_indices_are_owned_and_invalid_handles_are_inert() {
    let mut model = IrModel::new("event_array".to_owned(), 1).unwrap();
    model.events.push(IrEvent::new("event_one".to_owned()));
    model.events.push(IrEvent::new("event_two".to_owned()));
    model.events.push(IrEvent::new_array(
        "event_table".to_owned(),
        vec![(2, 1)],
        vec![0, 1],
    ));
    let ctx = RCtx {
        value_backend: crate::sim::value_backend::ValueBackend::Legacy,
        model: &model,
        effects: &crate::sim::execution::EffectSummaries::new(&model),
        func: None,
        sampled: false,
        activation_label: None,
        constants: None,
        sampled_reads: &SampledReads::default(),
    };
    let mut frame = Frame::new(&ctx);
    let specs = frame
        .event_specs(
            &[(
                IrWaitSrc::Event(IrEventRef::Array {
                    array: 2,
                    indices: vec![number(1, 32)],
                }),
                IrEdge::Any,
            )],
            true,
        )
        .unwrap();
    frame.line(format!("llg_arm_expressions(NULL, {specs}, 1);"));
    assert!(frame.slots.iter().all(|used| !used));
    let body = frame.body();
    let select = body
        .find("llg_event_array_select(event_table__elements")
        .unwrap();
    let destroy = body[select..].find("sv4_destroy(").unwrap() + select;
    let wait = body.find("llg_arm_expressions(").unwrap();
    assert!(select < destroy && destroy < wait);
    assert!(body.contains("llg_event_t _llg_null_event_"));
    assert!(body.contains("{ NULL }"));
    assert!(!body.contains(".event = NULL"));
}

mod batch120;
mod bound_updates;

mod udp;
