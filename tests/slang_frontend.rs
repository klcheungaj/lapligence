use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use llg::ffi::slang::{
    self, CompileOptions, CompileRequest, ConstantValue, DiagnosticProvider, DiagnosticSeverity,
    LibrarySource, Limits, SlangErrorKind, Source,
};

fn request<'a>(sources: &'a [Source<'a>], options: &'a CompileOptions) -> CompileRequest<'a> {
    CompileRequest {
        sources,
        library_sources: &[],
        options,
    }
}

fn compile_valid(request: &CompileRequest<'_>) -> Result<slang::Snapshot, String> {
    let snapshot = slang::compile(request).map_err(|error| error.to_string())?;
    if snapshot.has_errors() {
        Err(format!("blocking diagnostics: {:?}", snapshot.diagnostics))
    } else {
        Ok(snapshot)
    }
}

fn integer_value(snapshot: &slang::Snapshot, constant_id: u64) -> Option<u64> {
    let constant = snapshot.constants.get(usize::try_from(constant_id).ok()?)?;
    match &constant.value {
        ConstantValue::Integer {
            value_words,
            unknown_words,
            ..
        } if unknown_words.iter().all(|word| *word == 0) => value_words.first().copied(),
        _ => None,
    }
}

#[test]
fn captures_owned_hierarchy_and_resolved_parameter_values() {
    let source = Source::compilation_unit(
        "hierarchy.sv",
        r#"
module child #(parameter int WIDTH = 1);
endmodule

module top #(parameter int BASE = 3);
    child #(.WIDTH(BASE + 2)) u_child();
endmodule
"#,
    );
    let sources = [source];
    let options = CompileOptions {
        top_modules: vec!["top".into()],
        parameter_overrides: vec![slang::ParameterOverride {
            name: "BASE".into(),
            value: "7".into(),
        }],
        ..CompileOptions::default()
    };

    let snapshot =
        compile_valid(&request(&sources, &options)).expect("valid hierarchy should compile");
    assert!(!snapshot.has_errors());
    assert!(snapshot.analysis_ran());

    let top = snapshot
        .instances
        .iter()
        .find(|instance| instance.name == "top")
        .expect("top instance");
    let child = snapshot
        .instances
        .iter()
        .find(|instance| instance.name == "u_child")
        .expect("child instance");
    assert_eq!(child.parent_id, Some(top.id));
    assert_eq!(child.definition_name, "child");

    let width = snapshot
        .parameters
        .iter()
        .find(|parameter| parameter.owner_instance_id == child.id && parameter.name == "WIDTH")
        .expect("resolved child WIDTH parameter");
    assert_eq!(
        integer_value(
            &snapshot,
            width.constant_id.expect("value parameter has a constant")
        ),
        Some(9)
    );

    // Native snapshot storage has already been destroyed by the FFI facade.
    assert_eq!(snapshot.files[0].name, "hierarchy.sv");
    assert!(snapshot
        .types
        .iter()
        .any(|ty| ty.is_signed && ty.bit_width == 32));
}

#[test]
fn library_name_bytes_consume_the_native_source_budget() {
    let sources = [Source::compilation_unit(
        "top.sv",
        "module top; endmodule\n",
    )];
    let library_sources = [LibrarySource {
        name: "library.sv",
        text: "module library; endmodule\n",
        raw: None,
        library: "named_library",
        is_library_map: false,
        macro_file_name: None,
    }];
    let max_source_bytes = (sources[0].name.len()
        + sources[0].text.len()
        + library_sources[0].name.len()
        + library_sources[0].text.len()) as u64;
    let options = CompileOptions {
        limits: Limits {
            max_source_bytes,
            ..Limits::default()
        },
        ..CompileOptions::default()
    };
    let error = slang::compile(&CompileRequest {
        sources: &sources,
        library_sources: &library_sources,
        options: &options,
    })
    .expect_err("library-name metadata must consume the source budget");
    assert_eq!(error.kind(), SlangErrorKind::LimitExceeded);
    assert!(error.message().contains("source"));
}

#[test]
fn aggregate_member_limit_rejects_before_member_storage_allocation() {
    let sources = [Source::compilation_unit(
        "aggregate-limit.sv",
        r#"
typedef struct {
    logic first;
    logic second;
} pair_t;
module top;
    pair_t value;
endmodule
"#,
    )];
    let options = CompileOptions {
        limits: Limits {
            max_type_members: 1,
            ..Limits::default()
        },
        ..CompileOptions::default()
    };
    let error = slang::compile(&CompileRequest {
        sources: &sources,
        library_sources: &[],
        options: &options,
    })
    .expect_err("aggregate members must honor the capture ceiling");
    assert_eq!(error.kind(), SlangErrorKind::LimitExceeded);
    assert!(error.message().contains("type member"));
}

#[test]
fn syntax_diagnostics_remain_owned_and_checked_compile_rejects_them() {
    let sources = [Source::compilation_unit(
        "broken.sv",
        "module broken(input logic a; endmodule\n",
    )];
    let options = CompileOptions::default();

    let snapshot = slang::compile(&request(&sources, &options))
        .expect("HDL errors belong in a successful snapshot");
    assert!(snapshot.has_errors());
    assert!(!snapshot.diagnostics.is_empty());
    assert!(snapshot.diagnostics.iter().any(|diagnostic| matches!(
        diagnostic.severity,
        DiagnosticSeverity::Error | DiagnosticSeverity::Fatal
    )));
    assert!(snapshot.diagnostics.iter().any(|diagnostic| {
        diagnostic
            .primary
            .is_some_and(|range| range.file_id == snapshot.files[0].id)
    }));

    let owned_sources = [llg::core::compile::OwnedSource::compilation_unit(
        "broken.sv",
        "module broken(input logic a; endmodule\n",
    )];
    let error = llg::core::compile::compile_sources_checked(
        &owned_sources,
        &llg::core::compile::CompileOpts::default(),
    )
    .expect_err("checked facade must reject the same diagnostics");
    assert!(matches!(
        error,
        llg::core::compile::CompileError::FrontendDiagnostics(ref diagnostics)
            if !diagnostics.is_empty()
    ));
}

#[test]
fn statements_after_a_failed_loop_header_keep_their_blocks() {
    // A `for` whose header fails to bind skips its body, so the labeled and
    // named blocks inside it are never consumed. Later labeled statements,
    // named blocks and `foreach` loops must still find their own blocks: the
    // The frontend must not dereference a missing block and crash here.
    let source = "module t; integer y; initial begin\n\
                  for (x = 0; x < 3; x = x + 1) begin : inner l1: y = 1; end\n\
                  named: begin l2: y = 2; z = 1; end\n\
                  l3: y = 3;\n\
                  foreach (q[i]) l4: y = 4;\n\
                  end endmodule\n";
    // The IEEE 1364-2001 form of the original report: `cover`/`assert` are
    // plain identifiers there (and `int` is not a type), so the loop header
    // fails and the labeled items are malformed statements.
    let legacy = "module tb; int x; initial begin\n\
                  for (x = -1; x < 3; x++) begin dc: cover #0 (x == 0); end\n\
                  im2: assert (x == 7) else $display(\"im2 failed\");\n\
                  end endmodule\n";
    for (name, text, edition, undeclared) in [
        (
            "skipped-loop.sv",
            source,
            slang::LanguageEdition::SystemVerilog2009,
            vec!["'x'", "'z'", "'q'"],
        ),
        (
            "skipped-loop-2001.v",
            legacy,
            slang::LanguageEdition::Verilog2001,
            Vec::new(),
        ),
    ] {
        let sources = [Source::compilation_unit(name, text)];
        let options = CompileOptions {
            edition,
            ..CompileOptions::default()
        };
        let snapshot = slang::compile(&request(&sources, &options))
            .expect("HDL errors belong in a successful snapshot");
        assert!(snapshot.has_errors(), "{name}: {:?}", snapshot.diagnostics);
        for identifier in undeclared {
            let message = format!("use of undeclared identifier {identifier}");
            assert!(
                snapshot
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message == message),
                "{name}: missing `{message}` in {:?}",
                snapshot.diagnostics
            );
        }
    }
}

#[test]
fn transparent_members_do_not_shadow_themselves() {
    // A specify-block specparam and an anonymous-program member are hoisted
    // into the enclosing scope as transparent copies of themselves; the
    // shadowing analysis must not report the symbol against its own copy,
    // while a block variable that hides a module variable still warns.
    let source = "package pk;\n\
                  program; function automatic int scaled(int x); return 2 * x; endfunction endprogram\n\
                  endpackage\n\
                  program; function int twice(int x); return 2 * x; endfunction endprogram\n\
                  module m(input a, output y);\n\
                  assign y = a;\n\
                  specify specparam t2 = 3; (a => y) = t2; endspecify\n\
                  endmodule\n\
                  module tb;\n\
                  logic a; wire y; int v;\n\
                  m u(.a(a), .y(y));\n\
                  initial begin : blk int v; v = 1; a = v[0]; end\n\
                  endmodule\n\
                  program pr; int r; initial r = twice(pk::scaled(1)); endprogram\n";
    let sources = [Source::compilation_unit("shadow.sv", source)];
    let options = CompileOptions::default();
    let snapshot = slang::compile(&request(&sources, &options))
        .expect("HDL errors belong in a successful snapshot");
    assert!(!snapshot.has_errors(), "{:?}", snapshot.diagnostics);
    let shadows: Vec<&str> = snapshot
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .filter(|message| message.contains("shadows a declaration"))
        .collect();
    assert_eq!(
        shadows,
        ["'v' shadows a declaration in an outer scope"],
        "{:?}",
        snapshot.diagnostics
    );
}

#[test]
fn malformed_and_semantically_invalid_sources_report_exact_slang_diagnostics() {
    struct RejectionCase {
        name: &'static str,
        source: &'static str,
        diagnostic: &'static str,
        message: &'static str,
    }

    let cases = [
        RejectionCase {
            name: "missing-semicolon.sv",
            source: "// llg-test-fixture: tests/slang_frontend.rs/missing-semicolon.sv\nmodule top; logic value endmodule",
            diagnostic: "ExpectedToken",
            message: "expected ';'",
        },
        RejectionCase {
            name: "unclosed-block.sv",
            source: "// llg-test-fixture: tests/slang_frontend.rs/unclosed-block.sv\nmodule top; initial begin $display(\"x\"); endmodule",
            diagnostic: "ExpectedToken",
            message: "expected 'end'",
        },
        RejectionCase {
            name: "malformed-expression.sv",
            source: "// llg-test-fixture: tests/slang_frontend.rs/malformed-expression.sv\nmodule top; logic value; assign value = 1 + ; endmodule",
            diagnostic: "ExpectedExpression",
            message: "expected expression",
        },
        RejectionCase {
            name: "packed-union-pattern.sv",
            source: "// llg-test-fixture: tests/slang_frontend.rs/packed-union-pattern.sv\nmodule top; typedef union packed { logic [7:0] a; bit [7:0] b; } u_t; u_t value = '{a: 8'h1}; endmodule",
            diagnostic: "AssignmentPatternMissingElements",
            message: "not all elements of array are covered by an assignment pattern key",
        },
        RejectionCase {
            name: "unpacked-union-pattern.sv",
            source: "// llg-test-fixture: tests/slang_frontend.rs/unpacked-union-pattern.sv\nmodule top; typedef union { logic [7:0] a; bit [7:0] b; } u_t; u_t value = '{a: 8'h1}; endmodule",
            diagnostic: "BadAssignmentPatternType",
            message: "invalid target type 'u_t' for assignment pattern",
        },
        RejectionCase {
            name: "chandle-binary-logical.sv",
            source: "// llg-test-fixture: tests/slang_frontend.rs/chandle-binary-logical.sv\nmodule top; chandle value; initial if (1'b0 || value) $finish; endmodule",
            diagnostic: "BadBinaryExpression",
            message: "invalid operands to binary expression ('bit[0:0]' and 'chandle')",
        },
        RejectionCase {
            name: "missing-port.sv",
            source: "// llg-test-fixture: tests/slang_frontend.rs/missing-port.sv\nmodule child; endmodule module top; logic signal; child inst(.clk(signal)); endmodule",
            diagnostic: "PortDoesNotExist",
            message: "port 'clk' does not exist in 'child'",
        },
    ];

    for case in cases {
        let sources = [Source::compilation_unit(case.name, case.source)];
        let options = CompileOptions::default();
        let snapshot = slang::compile(&request(&sources, &options))
            .unwrap_or_else(|error| panic!("{} startup failure: {error}", case.name));
        let diagnostic = snapshot
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.name == case.diagnostic)
            .unwrap_or_else(|| {
                panic!(
                    "{} must report {}: {:?}",
                    case.name, case.diagnostic, snapshot.diagnostics
                )
            });
        assert_eq!(
            diagnostic.severity,
            DiagnosticSeverity::Error,
            "{}",
            case.name
        );
        assert_eq!(
            diagnostic.provider,
            DiagnosticProvider::Compilation,
            "{}",
            case.name
        );
        assert_eq!(diagnostic.message, case.message, "{}", case.name);

        let range = diagnostic
            .primary
            .unwrap_or_else(|| panic!("{} diagnostic must have a source range", case.name));
        assert_eq!(range.file_id, snapshot.files[0].id, "{}", case.name);
        let start = usize::try_from(range.start).expect("diagnostic start fits usize");
        let end = usize::try_from(range.end).expect("diagnostic end fits usize");
        assert!(
            start <= end && end <= case.source.len(),
            "{} invalid diagnostic range {start}..{end}",
            case.name
        );
        assert!(
            case.source.is_char_boundary(start) && case.source.is_char_boundary(end),
            "{} diagnostic range must follow source byte boundaries",
            case.name
        );
        assert_eq!(
            case.source[..start]
                .bytes()
                .filter(|byte| *byte == b'\n')
                .count(),
            1,
            "{} diagnostic must point into the single HDL source line",
            case.name
        );

        let owned_sources = [llg::core::compile::OwnedSource::compilation_unit(
            case.name,
            case.source,
        )];
        let checked = llg::core::compile::compile_sources_checked(
            &owned_sources,
            &llg::core::compile::CompileOpts::default(),
        );
        match checked {
            Err(llg::core::compile::CompileError::FrontendDiagnostics(diagnostics)) => {
                assert!(
                    diagnostics.iter().any(|checked| {
                        checked.file.as_deref() == Some(case.name)
                            && checked.message == diagnostic.message
                    }),
                    "{} checked facade lost the exact frontend diagnostic: {diagnostics:?}",
                    case.name
                );
            }
            Err(error) => panic!("{} returned the wrong error class: {error}", case.name),
            Ok(_) => panic!("{} checked facade exposed an invalid snapshot", case.name),
        }
    }
}

#[test]
fn invalid_requests_are_startup_failures() {
    let options = CompileOptions::default();
    let error = slang::compile(&request(&[], &options))
        .expect_err("empty request must be a startup failure");
    assert_eq!(error.kind(), SlangErrorKind::InvalidArgument);
    assert!(error.message().contains("source"));
}

#[test]
fn resource_limits_accept_the_boundary_and_reject_the_next_record() {
    let top_only = [Source::compilation_unit(
        "top.sv",
        "module top; endmodule\n",
    )];
    let exact_options = CompileOptions {
        limits: slang::Limits {
            max_sources: 1,
            max_instances: 1,
            ..slang::Limits::default()
        },
        ..CompileOptions::default()
    };
    compile_valid(&request(&top_only, &exact_options))
        .expect("one source and one instance meet the exact limits");

    let two_sources = [
        Source::compilation_unit("first.sv", "module first; endmodule\n"),
        Source::compilation_unit("second.sv", "module second; endmodule\n"),
    ];
    let error = slang::compile(&request(&two_sources, &exact_options))
        .expect_err("second source must cross max_sources");
    assert_eq!(error.kind(), SlangErrorKind::LimitExceeded);

    let nested = [Source::compilation_unit(
        "nested.sv",
        "module child; endmodule\nmodule top; child u_child(); endmodule\n",
    )];
    let options = CompileOptions {
        top_modules: vec!["top".into()],
        ..exact_options
    };
    let error = slang::compile(&request(&nested, &options))
        .expect_err("child instance must cross the native max_instances limit");
    assert_eq!(error.kind(), SlangErrorKind::LimitExceeded);
}

#[test]
fn udp_capture_applies_the_row_ceiling_before_export_growth() {
    let sources = [Source::compilation_unit(
        "udp-limit.sv",
        r#"
primitive limited_udp(out, a, b, c);
    output out;
    input a, b, c;
    table
        0 0 0 : 0;
        0 0 1 : 1;
        0 1 0 : 0;
        0 1 1 : 1;
        1 0 0 : 0;
    endtable
endprimitive
"#,
    )];
    let options = CompileOptions {
        limits: slang::Limits {
            max_semantic_edges: 4,
            ..slang::Limits::default()
        },
        ..CompileOptions::default()
    };
    let error = slang::compile(&request(&sources, &options))
        .expect_err("UDP rows must be bounded during native capture");
    assert_eq!(error.kind(), SlangErrorKind::LimitExceeded);
    assert!(error.message().contains("UDP row limit"));
}

#[test]
fn udp_limit_cannot_exceed_the_native_hard_ceiling() {
    let sources = [Source::compilation_unit(
        "udp-limit-ceiling.sv",
        "module top; endmodule\n",
    )];
    let options = CompileOptions {
        limits: slang::Limits {
            max_semantic_edges: u64::MAX,
            ..slang::Limits::default()
        },
        ..CompileOptions::default()
    };
    let error = slang::compile(&request(&sources, &options))
        .expect_err("raw u64::MAX must not bypass the native semantic-edge ceiling");
    assert_eq!(error.kind(), SlangErrorKind::LimitExceeded);
    assert!(error.message().contains("native hard ceiling"));
}

#[test]
fn warnings_do_not_turn_a_valid_snapshot_into_failure() {
    let sources = [Source::compilation_unit(
        "warning.sv",
        "module top; logic [3:0] value = 32'hffff_ffff; endmodule\n",
    )];
    let options = CompileOptions::default();
    let snapshot = compile_valid(&request(&sources, &options))
        .expect("warnings should preserve frontend success");

    assert!(snapshot
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == DiagnosticSeverity::Warning));
    assert!(!snapshot.has_errors());
}

#[test]
fn analysis_diagnostics_include_unused_checks_and_quiet_controls() {
    let sources = [Source::compilation_unit(
        "analysis.sv",
        r#"
module top(input logic source_value, output logic sink_value);
    logic dead_value;
    logic observed_value;
    always_comb begin
        observed_value = source_value;
        sink_value = observed_value;
    end
endmodule
"#,
    )];
    let options = CompileOptions::default();
    let snapshot = compile_valid(&request(&sources, &options))
        .expect("analysis warnings should preserve success");
    let analysis: Vec<_> = snapshot
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.provider == DiagnosticProvider::Analysis)
        .collect();
    assert!(analysis
        .iter()
        .any(|diagnostic| diagnostic.message.contains("dead_value")));
    assert!(!analysis
        .iter()
        .any(|diagnostic| diagnostic.message.contains("observed_value")));
}

#[test]
fn repeated_compiles_return_independent_owned_snapshots() {
    let options = CompileOptions::default();
    let snapshots: Vec<_> = (0..16)
        .map(|index| {
            let text = format!("module top #(parameter int INDEX = {index}); endmodule\n");
            let sources = [Source::compilation_unit("repeat.sv", &text)];
            slang::compile(&request(&sources, &options)).expect("repeated compile")
        })
        .collect();

    for (index, snapshot) in snapshots.iter().enumerate() {
        let parameter = snapshot
            .parameters
            .iter()
            .find(|parameter| parameter.name == "INDEX")
            .expect("INDEX parameter");
        assert_eq!(
            integer_value(snapshot, parameter.constant_id.expect("constant id")),
            Some(index as u64)
        );
        assert_eq!(snapshot.files[0].name, "repeat.sv");
    }
}

#[test]
fn concurrent_compiles_keep_project_state_isolated() {
    let workers: Vec<_> = (0..4_u64)
        .map(|index| {
            std::thread::spawn(move || {
                let name = format!("project_{index}.sv");
                let text = format!(
                    "module top #(parameter longint unsigned PROJECT = {index}); endmodule\n"
                );
                let sources = [Source::compilation_unit(&name, &text)];
                let options = CompileOptions::default();
                compile_valid(&request(&sources, &options)).expect("concurrent project compile")
            })
        })
        .collect();

    for (index, worker) in workers.into_iter().enumerate() {
        let snapshot = worker.join().expect("Slang worker did not panic");
        assert_eq!(snapshot.files[0].name, format!("project_{index}.sv"));
        let parameter = snapshot
            .parameters
            .iter()
            .find(|parameter| parameter.name == "PROJECT")
            .expect("PROJECT parameter");
        assert_eq!(
            integer_value(&snapshot, parameter.constant_id.expect("constant id")),
            Some(index as u64)
        );
    }
}

#[test]
fn systemverilog_string_parameters_preserve_non_utf8_bytes() {
    let sources = [Source::compilation_unit(
        "bytes.sv",
        r#"module top #(parameter string PAYLOAD = "\377\000A"); endmodule
"#,
    )];
    let options = CompileOptions::default();
    let snapshot = compile_valid(&request(&sources, &options))
        .expect("byte-valued string parameter should compile");
    let parameter = snapshot
        .parameters
        .iter()
        .find(|parameter| parameter.name == "PAYLOAD")
        .expect("PAYLOAD parameter");
    let constant = snapshot
        .constants
        .get(
            usize::try_from(parameter.constant_id.expect("string constant"))
                .expect("constant id fits usize"),
        )
        .expect("constant record");
    // Slang applies the language's integral-to-string conversion and removes
    // zero bytes; the remaining 0xff must still cross the ABI losslessly.
    assert_eq!(constant.value, ConstantValue::String(vec![0xff, b'A']));
}

#[test]
fn constant_payloads_preserve_four_state_and_float_domains() {
    let sources = [Source::compilation_unit(
        "constants.sv",
        r#"
module top #(
    parameter logic [3:0] MASK = 4'b10xz,
    parameter real REAL_VALUE = 1.25,
    parameter shortreal SHORT_VALUE = 1.5
);
endmodule
"#,
    )];
    let options = CompileOptions::default();
    let snapshot =
        compile_valid(&request(&sources, &options)).expect("typed constants should compile");
    let value = |name: &str| {
        let parameter = snapshot
            .parameters
            .iter()
            .find(|parameter| parameter.name == name)
            .unwrap_or_else(|| panic!("missing {name} parameter"));
        &snapshot.constants[usize::try_from(parameter.constant_id.expect("constant id"))
            .expect("constant id fits usize")]
        .value
    };

    assert_eq!(
        value("MASK"),
        &ConstantValue::Integer {
            is_signed: false,
            bit_width: 4,
            value_words: vec![0b1001],
            unknown_words: vec![0b0011],
        }
    );
    assert_eq!(value("REAL_VALUE"), &ConstantValue::Real(1.25));
    assert_eq!(value("SHORT_VALUE"), &ConstantValue::ShortReal(1.5));
}

#[test]
fn admitted_include_buffers_resolve_without_filesystem_reads() {
    let sources = [
        Source::compilation_unit(
            "/virtual/project/src/top.sv",
            "`include \"cached.svh\"\nmodule top #(parameter int VALUE = `CACHED_VALUE); endmodule\n",
        ),
        Source::include(
            "/virtual/project/include/cached.svh",
            "`define CACHED_VALUE 37\n",
        ),
    ];
    let options = CompileOptions {
        include_dirs: vec!["/virtual/project/include".into()],
        ..CompileOptions::default()
    };
    let snapshot = compile_valid(&request(&sources, &options))
        .expect("admitted include should resolve from the source cache");
    let value = snapshot
        .parameters
        .iter()
        .find(|parameter| parameter.name == "VALUE")
        .and_then(|parameter| parameter.constant_id)
        .and_then(|id| integer_value(&snapshot, id));
    assert_eq!(value, Some(37));
}

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn unique_temp_dir() -> PathBuf {
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "llg-slang-admission-{}-{sequence}",
        std::process::id()
    ))
}

#[test]
fn existing_unadmitted_absolute_include_cannot_leak_into_elaboration() {
    let dir = unique_temp_dir();
    std::fs::create_dir(&dir).expect("create isolated test directory");
    let header = dir.join("external.svh");
    std::fs::write(&header, "`define EXTERNAL_SECRET 991\n").expect("write external header");
    let include_path = header.to_string_lossy().replace('\\', "/");
    let text = format!(
        "`include \"{include_path}\"\nmodule top #(parameter int LEAK = `EXTERNAL_SECRET); endmodule\n"
    );
    let sources = [Source::compilation_unit("top.sv", &text)];
    let options = CompileOptions::default();

    let snapshot = slang::compile(&request(&sources, &options))
        .expect("denied include should be represented by diagnostics");
    assert!(snapshot.has_errors());
    assert!(snapshot
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.name == "CouldNotOpenIncludeFile"));
    assert!(!snapshot.files.iter().any(|file| file.name == include_path));
    assert!(!snapshot.parameters.iter().any(|parameter| {
        parameter.name == "EXTERNAL_SECRET"
            || parameter
                .constant_id
                .and_then(|id| integer_value(&snapshot, id))
                == Some(991)
    }));

    std::fs::remove_file(&header).expect("remove external header");
    std::fs::remove_dir(&dir).expect("remove isolated test directory");
}

/// The `perf/corpus/many_processes.sv` register shape: `N` clocked processes
/// plus `N` one-bit continuous assignments to one `N`-bit net.
const MANY_REGISTER_PROCESSES: &str = r#"
module many_registers #(parameter integer N = 1, parameter integer EDGES = 2);
    logic clk = 0;
    wire [N-1:0] d;
    integer ones = 0;
    integer d_ones = 0;
    integer edge_index;
    genvar i;
    for (i = 0; i < N; i = i + 1) begin : workers
        assign d[i] = i[0];
        always @(posedge clk) begin
            static logic q;
            q <= d[i];
            if (edge_index == EDGES - 1) begin
                ones = ones + (q === 1'b1);
                d_ones = d_ones + (d[i] === 1'b1);
            end
        end
    end
endmodule
"#;

fn many_register_options(processes: usize, limits: Limits) -> CompileOptions {
    CompileOptions {
        top_modules: vec!["many_registers".into()],
        parameter_overrides: vec![slang::ParameterOverride {
            name: "N".into(),
            value: processes.to_string(),
        }],
        limits,
        ..CompileOptions::default()
    }
}

#[test]
fn exhausted_export_budgets_name_their_limit() {
    let sources = [Source::compilation_unit(
        "many_registers.sv",
        MANY_REGISTER_PROCESSES,
    )];
    for (limits, expected) in [
        (
            Limits {
                max_output_bytes: 64 * 1024,
                ..Limits::default()
            },
            "export byte limit exceeded (limit=65536,",
        ),
        (
            Limits {
                max_semantic_nodes: 100,
                ..Limits::default()
            },
            "semantic node limit exceeded (limit=100, needs about ",
        ),
        (
            Limits {
                max_semantic_edges: 100,
                ..Limits::default()
            },
            "semantic edge limit exceeded (limit=100)",
        ),
        (
            Limits {
                max_constants: 4,
                ..Limits::default()
            },
            "constant limit exceeded (limit=4)",
        ),
    ] {
        let options = many_register_options(64, limits);
        let error = slang::compile(&request(&sources, &options))
            .expect_err("64 processes exceed the tiny budget");
        assert_eq!(error.kind(), SlangErrorKind::LimitExceeded);
        assert!(error.message().contains(expected), "{}", error.message());
    }
}

#[test]
fn exhausted_node_budgets_report_about_the_nodes_needed() {
    let sources = [Source::compilation_unit(
        "many_registers.sv",
        MANY_REGISTER_PROCESSES,
    )];
    for editor in [false, true] {
        let compile = |limits| {
            let options = CompileOptions {
                editor,
                ..many_register_options(64, limits)
            };
            slang::compile(&request(&sources, &options))
        };
        let needed = compile(Limits::default())
            .expect("the default budget admits 64 processes")
            .semantic_nodes
            .len();
        let error = compile(Limits {
            max_semantic_nodes: 100,
            ..Limits::default()
        })
        .expect_err("64 processes exceed 100 nodes");
        let reported: usize = error
            .message()
            .split("needs about ")
            .nth(1)
            .and_then(|text| text.split(')').next())
            .and_then(|text| text.parse().ok())
            .unwrap_or_else(|| panic!("{}", error.message()));
        assert!(
            reported.abs_diff(needed) <= needed / 20,
            "editor={editor}: reported {reported}, needed {needed}"
        );
    }

    // Declaration-only capture walks the design in no one pass to count.
    let options = CompileOptions {
        library_units: true,
        limits: Limits {
            max_semantic_nodes: 4,
            ..Limits::default()
        },
        ..CompileOptions::default()
    };
    let error = slang::compile(&request(&sources, &options)).expect_err("four nodes are too few");
    assert!(
        error
            .message()
            .contains("semantic node limit exceeded (limit=4)"),
        "{}",
        error.message()
    );
}

#[test]
fn simulator_limits_are_unbounded_and_default_limits_are_unchanged() {
    let simulator = Limits::simulator();
    // Byte and value-bit budgets have no ceiling; record counts and source
    // buffers sit at their structural native ceilings.
    assert_eq!(simulator.max_output_bytes, u64::MAX);
    assert_eq!(simulator.max_source_bytes, u64::MAX);
    assert_eq!(simulator.max_value_bits, u64::MAX);
    assert_eq!(simulator.max_sources, slang::NATIVE_MAX_SOURCES);
    for count in [
        simulator.max_diagnostics,
        simulator.max_instances,
        simulator.max_parameters,
        simulator.max_types,
        simulator.max_related_diagnostics,
        simulator.max_semantic_nodes,
        simulator.max_semantic_edges,
        simulator.max_lexical_tokens,
        simulator.max_type_ranges,
        simulator.max_type_members,
        simulator.max_constants,
    ] {
        assert_eq!(count, slang::NATIVE_MAX_RECORDS);
    }
    assert_eq!(slang::NATIVE_MAX_RECORDS, u64::from(u32::MAX));
    // Interactive and library callers keep their established budgets.
    let default = Limits::default();
    assert_eq!(default.max_sources, 4_096);
    assert_eq!(default.max_source_bytes, 128 * 1024 * 1024);
    assert_eq!(default.max_output_bytes, 256 * 1024 * 1024);
    assert_eq!(default.max_semantic_nodes, 4_000_000);
    assert_eq!(default.max_semantic_edges, 16_000_000);
    assert_eq!(default.max_constants, 1_000_000);

    let sources = [Source::compilation_unit(
        "many_registers.sv",
        MANY_REGISTER_PROCESSES,
    )];
    let options = many_register_options(16, simulator);
    let snapshot = compile_valid(&request(&sources, &options))
        .expect("the native ceilings are accepted request limits");
    assert!(!snapshot.semantic_nodes.is_empty());

    let over_ceiling = Limits {
        max_semantic_edges: slang::NATIVE_MAX_RECORDS + 1,
        ..simulator
    };
    let options = many_register_options(16, over_ceiling);
    let error = slang::compile(&request(&sources, &options))
        .expect_err("an edge budget above the native ceiling is rejected");
    assert_eq!(error.kind(), SlangErrorKind::LimitExceeded);
}

/// Heavy (tens of seconds and several GiB in an optimized build): a design
/// whose export exceeds both the former 256 MiB simulator budget and the
/// former 512 MiB native export ceiling. Run with
/// `scripts/run-tests.sh --test-work-dir /build --run-ignored only -E 'test(whole_design_over_the_former_export_budget)'`.
#[test]
#[ignore = "heavy: tens of seconds and several GiB; see the doc comment for the command"]
fn whole_design_over_the_former_export_budget_compiles_with_simulator_limits() {
    const PROCESSES: usize = 40_000;
    const FORMER_NATIVE_EXPORT_CEILING: u64 = 512 * 1024 * 1024;
    let sources = [Source::compilation_unit(
        "many_registers.sv",
        MANY_REGISTER_PROCESSES,
    )];
    let options = many_register_options(PROCESSES, Limits::default());
    let error = slang::compile(&request(&sources, &options))
        .expect_err("the default library budget still bounds the export");
    assert_eq!(error.kind(), SlangErrorKind::LimitExceeded);
    assert!(error.message().contains("export byte limit exceeded"));

    let options = many_register_options(PROCESSES, Limits::simulator());
    let snapshot = compile_valid(&request(&sources, &options))
        .expect("the simulator budget admits the whole design");
    // The fixed-size node and edge records alone exceed the former budget.
    let record_bytes =
        snapshot.semantic_nodes.len() as u64 * 192 + snapshot.semantic_edges.len() as u64 * 32;
    assert!(
        record_bytes > FORMER_NATIVE_EXPORT_CEILING,
        "{record_bytes}"
    );
    let database = llg::core::db::Db::from_slang(&snapshot).expect("owned import");
    database.validate().expect("valid owned database");
}

#[test]
fn exhausted_export_string_budget_names_its_limit() {
    let sources = [Source::compilation_unit(
        "long_file_name.sv",
        "module tb; endmodule",
    )];
    let options = CompileOptions {
        top_modules: vec!["tb".into()],
        limits: Limits {
            // The ABI file record fits exactly; its nonempty name does not.
            max_output_bytes: 32,
            ..Limits::default()
        },
        ..CompileOptions::default()
    };
    let error = slang::compile(&request(&sources, &options)).expect_err("filename exceeds budget");
    assert_eq!(error.kind(), SlangErrorKind::LimitExceeded);
    assert!(
        error
            .message()
            .contains("export byte limit exceeded (limit=32, bytes=32,"),
        "{}",
        error.message()
    );
}

#[test]
fn high_fanout_generate_edges_keep_child_order_across_the_index_threshold() {
    for count in [31, 63, 64, 65, 256] {
        let source = format!("module tb; for (genvar i=0; i<{count}; i++) begin : g logic value = i[0]; end endmodule");
        let sources = [Source::compilation_unit("generate_edges.sv", &source)];
        let options = CompileOptions {
            top_modules: vec!["tb".into()],
            ..Default::default()
        };
        let snapshot = compile_valid(&request(&sources, &options)).unwrap();
        let array = snapshot
            .semantic_nodes
            .iter()
            .find(|node| node.name == "g" && node.kind == slang::SemanticKind::GenerateScope)
            .expect("generate array");
        let edges = &snapshot.semantic_edges
            [array.edge_start() as usize..(array.edge_start() + array.edge_count()) as usize];
        let blocks: Vec<_> = edges
            .iter()
            .filter(|edge| edge.role == slang::SemanticEdgeRole::Child)
            .filter(|edge| {
                snapshot.semantic_nodes[edge.target_id as usize].kind
                    == slang::SemanticKind::GenerateScope
            })
            .collect();
        assert_eq!(blocks.len(), count);
        for (ordinal, edge) in blocks.iter().enumerate() {
            let block = &snapshot.semantic_nodes[edge.target_id as usize];
            assert_eq!(block.name, format!("g[{ordinal}]"));
            assert_eq!(block.parent_id(), Some(array.id));
            assert_eq!(edge.index, blocks[0].index + ordinal as u32);
        }
        let database = llg::core::db::Db::from_slang(&snapshot).expect("owned import");
        database.validate().expect("valid indexed capture");
    }
}

#[test]
fn high_fanout_operand_roles_and_repeated_pattern_ids_survive_index_mutation() {
    const COUNT: usize = 128;
    let repeated = vec!["scalar"; COUNT].join(",");
    let source = format!("module tb; typedef logic [7:0] byte_t; wire scalar; wire [{high}:0] result; logic [7:0] rows [1:0][0:{high}]; initial rows = '{{byte_t: 1'b0}}; assign result = {{{repeated}}}; endmodule", high = COUNT-1);
    let sources = [Source::compilation_unit("operand_edges.sv", &source)];
    let options = CompileOptions {
        top_modules: vec!["tb".into()],
        ..Default::default()
    };
    let snapshot = compile_valid(&request(&sources, &options)).unwrap();
    for operation in [
        slang::SemanticOperation::Concat,
        slang::SemanticOperation::AssignmentPattern,
    ] {
        let node = snapshot
            .semantic_nodes
            .iter()
            .find(|node| {
                node.operation == operation
                    && (operation != slang::SemanticOperation::AssignmentPattern
                        || node.detail == "SimpleAssignmentPattern")
            })
            .expect("high-fanout expression");
        let edges = &snapshot.semantic_edges
            [node.edge_start() as usize..(node.edge_start() + node.edge_count()) as usize];
        let operands: Vec<_> = edges
            .iter()
            .filter(|edge| edge.role == slang::SemanticEdgeRole::Operand)
            .collect();
        assert_eq!(operands.len(), COUNT, "{operation:?}");
        for (ordinal, edge) in operands.iter().enumerate() {
            assert_eq!(edge.index as usize, ordinal);
        }
        assert!(!edges
            .iter()
            .any(|edge| edge.role == slang::SemanticEdgeRole::Child));
        if operation == slang::SemanticOperation::AssignmentPattern {
            assert!(operands
                .iter()
                .all(|edge| edge.target_id == operands[0].target_id));
        }
    }
    let database = llg::core::db::Db::from_slang(&snapshot).expect("owned import");
    database.validate().expect("valid indexed operand capture");
    let options = CompileOptions {
        limits: Limits {
            max_semantic_edges: 100,
            ..Default::default()
        },
        ..options
    };
    let error = slang::compile(&request(&sources, &options))
        .expect_err("high fanout still charges every edge");
    assert!(
        error
            .message()
            .contains("semantic edge limit exceeded (limit=100)"),
        "{}",
        error.message()
    );
}

fn metadata_request<'a>(
    sources: &'a [Source<'a>],
    defines: &'a [slang::Define],
    include_dirs: &'a [String],
    mode: slang::CompilationUnitMode,
) -> slang::MetadataRequest<'a> {
    slang::MetadataRequest {
        sources,
        defines,
        include_dirs,
        edition: slang::LanguageEdition::SystemVerilog2009,
        compilation_unit_mode: mode,
        max_source_bytes: 1024 * 1024,
    }
}

fn names(set: &std::collections::BTreeSet<String>) -> Vec<&str> {
    set.iter().map(String::as_str).collect()
}

#[test]
fn parse_metadata_reports_outermost_declarations_and_external_references() {
    let top = r#"`include "defs.svh"
module top;
  import ext_pkg::*;
  child u_child();
  `INSTANCE_OF(macro_child) u_macro();
  module nested; endmodule
  nested u_nested();
  local_udp u_udp(o, a);
  initial begin ScopeClass::run(); void'(std::randomize()); end
endmodule
primitive local_udp(output o, input a); table 0 : 0; 1 : 1; endtable endprimitive
interface bus_if; endinterface
program prog(bus_if port); endprogram
class LocalClass; endclass
package own_pkg; class InPackage; endclass endpackage
"#;
    let sources = [
        Source::compilation_unit("top.sv", top),
        Source {
            name: "inc/defs.svh",
            text: "`define INSTANCE_OF(name) name\n",
            raw: None,
            is_compilation_unit: false,
            is_library_map: false,
            macro_file_name: None,
        },
        Source::compilation_unit("broken.sv", "module broken; missing_child m(\n"),
    ];
    let include_dirs = ["inc".to_owned()];
    let units = slang::parse_metadata(&metadata_request(
        &sources,
        &[],
        &include_dirs,
        slang::CompilationUnitMode::Separate,
    ))
    .expect("metadata parse");
    assert_eq!(units.len(), 3);
    assert_eq!(
        names(&units[0].declared),
        [
            "LocalClass",
            "bus_if",
            "local_udp",
            "own_pkg",
            "prog",
            "top"
        ]
    );
    // Nested modules, declared primitives and interfaces, and the built-in
    // `std` package are not external; the macro-built instance resolves
    // through the admitted include buffer.
    assert_eq!(
        names(&units[0].referenced),
        ["ScopeClass", "child", "ext_pkg", "macro_child"]
    );
    assert_eq!(units[1], slang::DefinitionNames::default());
    // Parse errors are discarded; recovered names are still reported.
    assert_eq!(names(&units[2].declared), ["broken"]);
    assert_eq!(names(&units[2].referenced), ["missing_child"]);
}

#[test]
fn parse_metadata_applies_defines_and_merged_units() {
    let sources = [
        Source::compilation_unit(
            "a.sv",
            "`define CHILD_NAME merged_child\nmodule a; endmodule\n",
        ),
        Source::compilation_unit(
            "b.sv",
            "module b;\n`ifdef PICK\n  picked u();\n`else\n  `CHILD_NAME u();\n`endif\nendmodule\n",
        ),
    ];
    let separate = slang::parse_metadata(&metadata_request(
        &sources,
        &[],
        &[],
        slang::CompilationUnitMode::Separate,
    ))
    .expect("separate metadata");
    assert!(!separate[1].referenced.contains("merged_child"));
    let merged = slang::parse_metadata(&metadata_request(
        &sources,
        &[],
        &[],
        slang::CompilationUnitMode::Merged,
    ))
    .expect("merged metadata");
    assert_eq!(names(&merged[0].declared), ["a", "b"]);
    assert_eq!(names(&merged[0].referenced), ["merged_child"]);
    assert_eq!(merged[1], slang::DefinitionNames::default());
    let defines = [slang::Define {
        name: "PICK".to_owned(),
        value: None,
    }];
    let defined = slang::parse_metadata(&metadata_request(
        &sources,
        &defines,
        &[],
        slang::CompilationUnitMode::Separate,
    ))
    .expect("defined metadata");
    assert_eq!(names(&defined[1].referenced), ["picked"]);
}

#[test]
fn parse_metadata_rejects_library_maps_and_budget_overruns() {
    let map = [Source {
        name: "lib.map",
        text: "library work *.sv;\n",
        raw: None,
        is_compilation_unit: true,
        is_library_map: true,
        macro_file_name: None,
    }];
    let error = slang::parse_metadata(&metadata_request(
        &map,
        &[],
        &[],
        slang::CompilationUnitMode::Separate,
    ))
    .expect_err("library maps are not metadata units");
    assert_eq!(error.kind(), SlangErrorKind::InvalidArgument);

    let sources = [Source::compilation_unit(
        "big.sv",
        "module big; endmodule\n",
    )];
    let error = slang::parse_metadata(&slang::MetadataRequest {
        max_source_bytes: 8,
        ..metadata_request(&sources, &[], &[], slang::CompilationUnitMode::Separate)
    })
    .expect_err("source bytes are bounded");
    assert_eq!(error.kind(), SlangErrorKind::LimitExceeded);
}

const TYPED_OVERRIDE_DESIGN: &str = r#"package ov_pkg;
  typedef enum logic [1:0] {RED, GREEN, BLUE} color_t;
endpackage
module ov_top #(
  parameter string TEXT = "default",
  parameter ov_pkg::color_t COLOR = ov_pkg::RED,
  parameter type ELEM = int,
  parameter WIDE = 0,
  parameter logic signed [7:0] SMALL = 0
);
  localparam int FIXED = 1;
  ELEM elem;
  ov_child child();
endmodule
module ov_child #(parameter string TEXT = "child");
endmodule
"#;

fn override_options(overrides: &[(&str, &str)]) -> CompileOptions {
    CompileOptions {
        // No explicit top: the inferred top's parameters are classified.
        parameter_overrides: overrides
            .iter()
            .map(|(name, value)| slang::ParameterOverride {
                name: (*name).to_owned(),
                value: (*value).to_owned(),
            })
            .collect(),
        ..CompileOptions::default()
    }
}

fn top_parameter<'a>(snapshot: &'a slang::Snapshot, name: &str) -> &'a slang::Parameter {
    let top = snapshot
        .instances
        .iter()
        .find(|instance| instance.parent_id.is_none())
        .expect("one top instance");
    snapshot
        .parameters
        .iter()
        .find(|parameter| parameter.owner_instance_id == top.id && parameter.name == name)
        .unwrap_or_else(|| panic!("top parameter {name}"))
}

#[test]
fn parameter_overrides_convert_to_each_top_parameter_type() {
    let sources = [Source::compilation_unit("ov.sv", TYPED_OVERRIDE_DESIGN)];
    let options = override_options(&[
        ("TEXT", "a\\b \"c\"\t"),
        ("COLOR", "BLUE"),
        ("ELEM", "logic [4:0]"),
        ("WIDE", "-36893488147419103232"),
        ("SMALL", "-3"),
    ]);
    let snapshot = compile_valid(&request(&sources, &options)).expect("typed overrides");

    let text = top_parameter(&snapshot, "TEXT");
    let constant = &snapshot.constants[text.constant_id.expect("string value") as usize];
    assert_eq!(
        constant.value,
        ConstantValue::String(b"a\\b \"c\"\t".to_vec()),
        "bare text is the string's exact bytes"
    );
    let color = top_parameter(&snapshot, "COLOR");
    assert_eq!(
        integer_value(&snapshot, color.constant_id.unwrap()),
        Some(2)
    );
    let elem = top_parameter(&snapshot, "ELEM");
    let elem_type = &snapshot.types[elem.type_id.expect("overridden type") as usize];
    assert_eq!(elem_type.bit_width, 5);
    // -2^65 as a signed 67-bit value (66 value bits plus the sign bit):
    // 2^67 - 2^65 sets bits 65 and 66.
    let wide = top_parameter(&snapshot, "WIDE");
    let ConstantValue::Integer {
        is_signed,
        bit_width,
        value_words,
        unknown_words,
    } = &snapshot.constants[wide.constant_id.unwrap() as usize].value
    else {
        panic!("integer value");
    };
    assert!(*is_signed);
    assert_eq!(*bit_width, 67);
    assert_eq!(value_words, &[0, 0b110]);
    assert!(unknown_words.iter().all(|word| *word == 0));
    let small = top_parameter(&snapshot, "SMALL");
    assert_eq!(
        integer_value(&snapshot, small.constant_id.unwrap()),
        Some(0xFD)
    );

    // The child's same-named parameter is untouched.
    let child = snapshot
        .instances
        .iter()
        .find(|instance| instance.name == "child")
        .expect("child instance");
    let child_text = snapshot
        .parameters
        .iter()
        .find(|parameter| parameter.owner_instance_id == child.id && parameter.name == "TEXT")
        .expect("child parameter");
    assert_eq!(
        snapshot.constants[child_text.constant_id.unwrap() as usize].value,
        ConstantValue::String(b"child".to_vec())
    );
}

#[test]
fn parameter_override_rejections_name_the_override() {
    let sources = [Source::compilation_unit("ov.sv", TYPED_OVERRIDE_DESIGN)];
    for (overrides, expected) in [
        (
            vec![("FIXED", "2")],
            "parameter override 'FIXED' targets local parameter 'FIXED' of 'ov_top', which cannot be overridden",
        ),
        (
            vec![("COLOR", "1")],
            "parameter override value `1`: no implicit conversion from 'int' to 'color_t'",
        ),
        (
            vec![("ELEM", "[1:0]")],
            "'ELEM=[1:0]' is not a valid form of parameter override",
        ),
    ] {
        let options = override_options(&overrides);
        let snapshot = slang::compile(&request(&sources, &options)).expect("frontend runs");
        assert!(snapshot.has_errors(), "{overrides:?}");
        assert!(
            snapshot
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains(expected)),
            "{overrides:?}: {:?}",
            snapshot.diagnostics
        );
    }
}

/// The specializations of a generic class elaborate in order of creation, so
/// the diagnostics they repeat with different arguments keep their order and
/// number between runs (the frontend kept them in a table keyed by addresses).
#[test]
fn class_specialization_diagnostics_are_deterministic() {
    const CLASSES: usize = 24;
    let mut source = String::from("package p;\n");
    for class in 0..CLASSES {
        source.push_str(&format!("  class k{class}; endclass\n"));
    }
    source.push_str(
        "  class inner #(type T = int);\n\
         static function int f(); return T::missing; endfunction\n  endclass\n\
         class outer #(type T = int);\n\
         static function int f(); return inner#(T)::f(); endfunction\n  endclass\n\
         endpackage\nmodule m;\n  initial begin\n",
    );
    for class in 0..CLASSES {
        source.push_str(&format!("    void'(p::outer#(p::k{class})::f());\n"));
    }
    source.push_str("  end\nendmodule\n");
    let expected: Vec<String> = (0..CLASSES)
        .map(|class| format!("no member named 'missing' in class 'k{class}'"))
        .collect();
    // Snapshots kept alive move the heap between runs.
    let mut kept = Vec::new();
    for run in 0..4 {
        let sources = [Source {
            name: "order.sv",
            text: &source,
            raw: None,
            is_compilation_unit: true,
            is_library_map: false,
            macro_file_name: None,
        }];
        let options = CompileOptions::default();
        let snapshot = slang::compile(&request(&sources, &options)).expect("compile");
        let messages: Vec<&str> = snapshot
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.message.contains("'missing'"))
            .map(|diagnostic| diagnostic.message.as_str())
            .collect();
        assert_eq!(messages, expected, "run {run}");
        kept.push(snapshot);
    }
}
