//! No value-scope work where nothing is owned: a combinational member or a
//! plain frame takes its base mark only when code in it registers an owner,
//! and a plain frame keeps a few temporaries in a C array instead of a heap
//! scope. Every `.out` is the output of an industry-standard simulator on the
//! same source; the fixture readme says what each source exercises.
use super::sim_cli;
use super::sim_harness;
use llg::core::compile::{compile_sources_checked, CompileOpts, OwnedSource};
use llg::core::db::Db;
use llg::sim::codegen::{generate_from_db_with_codegen_options, CodegenOptions};

const SUITE: &str = "feature_completion/ki_simb_owners";

const MEMBER_SIGNATURE: &str = "(void* context, sv4_t* _llg_t, llg_comb_describe_t* describe) {\n";
const FRAME_BASE: &str = "llg_value_scope_t* _llg_frame_base = llg_value_scope_mark();";
const REGISTERING: [&str; 4] = [
    "llg_value_scope_begin",
    "llg_value_scope_register",
    "llg_ref_scope_begin_owned",
    "llg_native_ref_detached_",
];

/// The model C of the fixture `name` (top `tb`), with or without the VPI
/// catalog.
fn render(name: &str, vpi: bool) -> String {
    let path = format!(
        "{}/tests/fixtures/sim/{SUITE}/{name}.sv",
        env!("CARGO_MANIFEST_DIR")
    );
    let source = std::fs::read_to_string(&path).expect("fixture source");
    let compiled = compile_sources_checked(
        &[OwnedSource::compilation_unit(format!("{name}.sv"), &source)],
        &CompileOpts {
            top: Some("tb".to_owned()),
            ..Default::default()
        },
    )
    .expect("valid fixture");
    let database = Db::from_slang(&compiled.snapshot).expect("owned database");
    generate_from_db_with_codegen_options(
        &database,
        &CodegenOptions {
            vpi,
            ..Default::default()
        },
    )
    .expect("fixture emits C")
    .model_c
}

/// The bodies of the functions of `c` whose parameter list ends `signature`.
fn bodies<'c>(c: &'c str, signature: &str) -> Vec<&'c str> {
    c.match_indices(signature)
        .map(|(at, _)| {
            let body = &c[at + signature.len()..];
            &body[..body.find("\n}\n").unwrap_or(body.len())]
        })
        .collect()
}

/// The body of the plain function `name` of `c`.
fn function_body<'c>(c: &'c str, name: &str) -> &'c str {
    let start = c
        .match_indices(&format!("static void {name}("))
        .map(|(at, _)| at)
        .find(|at| c[*at..].find(") {\n") < c[*at..].find(";\n"))
        .unwrap_or_else(|| panic!("no definition of {name}: {c}"));
    let body = &c[start..];
    &body[..body.find("\n}\n").unwrap_or(body.len())]
}

/// A member function marks its frame exactly when its body registers an
/// owner, which none of these does: the member calling `widen`, whose
/// 128-bit local registers in the callee, takes no mark, and the callee
/// keeps its own; a narrow function takes none. With the VPI catalog the
/// narrow function's cells register, so it keeps its mark.
#[test]
fn members_mark_their_frames_only_with_owners() {
    for vpi in [false, true] {
        let c = render("members", vpi);
        let members = bodies(&c, MEMBER_SIGNATURE);
        assert!(members.len() >= 2, "vpi={vpi}: {c}");
        assert!(
            vpi || members.iter().any(|body| body.contains("fn_tb_widen(")),
            "{c}"
        );
        for body in &members {
            let registers = REGISTERING.iter().any(|call| body.contains(call));
            assert_eq!(body.contains(FRAME_BASE), registers, "vpi={vpi}: {body}");
            assert_eq!(
                body.contains("llg_value_scopes_end_since(_llg_frame_base);"),
                registers,
                "vpi={vpi}: {body}"
            );
        }
        // Its cell's node is outside the address index without the catalog.
        let widen = function_body(&c, "fn_tb_widen");
        let register = if vpi {
            "llg_value_scope_register("
        } else {
            "llg_value_scope_register_cells("
        };
        assert!(widen.contains(register), "vpi={vpi}: {widen}");
        assert!(widen.contains(FRAME_BASE), "vpi={vpi}: {widen}");
        let count_ones = function_body(&c, "fn_tb_count_ones");
        assert_eq!(
            count_ones.contains(FRAME_BASE),
            vpi,
            "vpi={vpi}: {count_ones}"
        );
    }
}

/// Plain functions keep up to eight temporaries in a zeroed C array that
/// each frame end destroys, and take no mark without owners; a function
/// with more temporaries, and every function of a model with the VPI
/// catalog, keeps the heap scope.
#[test]
fn plain_frames_keep_few_temporaries_on_the_stack() {
    let plain = render("temporaries", false);
    assert!(
        plain.contains("memset(_llg_t, 0, sizeof(_llg_t));"),
        "{plain}"
    );
    assert!(plain.contains("sv4_destroy_array(_llg_t, "), "{plain}");
    assert!(
        plain.contains("llg_value_scope_begin_temporaries("),
        "the function with many live temporaries: {plain}"
    );
    let catalog = render("temporaries", true);
    assert!(
        !catalog.contains("memset(_llg_t, 0, sizeof(_llg_t));"),
        "{catalog}"
    );
}

#[test]
fn members_with_and_without_owners_settle_alike() {
    let expected = include_str!("../fixtures/sim/feature_completion/ki_simb_owners/members.out");
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "members",
            expected,
            "INFO: members.sv:74:5: [SIM-001] (tb @ 4 ns) $finish called\n",
            &[],
            args,
        );
    }
}

#[test]
fn temporaries_across_returns_disables_and_callbacks() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_owners/temporaries.out");
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "temporaries",
            expected,
            "INFO: temporaries.sv:69:5: [SIM-001] (tb @ 50 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// The step-limit variables a host could pass on to the run.
const STEP_LIMITS: [&str; 3] = [
    "LLG_ZERO_LOOP_LIMIT",
    "LLG_PROCESS_STEP_LIMIT",
    "LLG_NONCONVERGENCE_LIMIT",
];

/// Two members that feed each other settle at time 1 within 103 passes of
/// the zero-delay limit, each member evaluation one pass: a limit of 102
/// stops the loop at the member that would take the 103rd, in both
/// optimizer modes, whether or not the members mark their frames.
#[test]
fn a_member_loop_stops_at_the_same_pass() {
    for &optimized in sim_harness::optimizer_modes() {
        let output = sim_cli::invoke_with_env(
            SUITE,
            "member_loop",
            optimized,
            &[],
            &[("LLG_ZERO_LOOP_LIMIT", "103")],
            &STEP_LIMITS[1..],
        );
        let seen = sim_cli::observed_output(&output);
        assert_eq!(output.status.code(), Some(0), "{optimized}: {seen}");
        assert_eq!(output.stdout, b"a=50 b=50\n", "{optimized}: {seen}");
    }
    sim_cli::reject_case_with_env(
        SUITE,
        "member_loop",
        "zero-delay loop detected at time 1 in process `tb.always_comb` (scheduler pass limit 102)",
        &[("LLG_ZERO_LOOP_LIMIT", "102")],
        &STEP_LIMITS[1..],
    );
}
